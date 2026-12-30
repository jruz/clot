mod names;

use crate::model::*;
use crate::runtime::Runtime;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn commands(module: &Module, span: &Span) -> Vec<String> {
    module
        .externs
        .iter()
        .filter(|command| command.span.file == span.file)
        .map(|command| command.text.clone())
        .collect()
}

#[derive(Default)]
struct Graph {
    active: BTreeSet<PathBuf>,
    loaded: BTreeMap<PathBuf, Rc<Exports>>,
    dependencies: Module,
    roots: BTreeSet<String>,
}

struct Exports {
    prefix: String,
    names: BTreeSet<String>,
}

#[derive(Default)]
struct Scope {
    aliases: BTreeMap<String, Rc<Exports>>,
    names: BTreeMap<String, String>,
}

pub fn link(file: &str, source: &str) -> Checked<Module> {
    let mut root = crate::parser::parse(file, source)?;
    let path = identity(Path::new(file)).map_err(|err| {
        error(
            &Span {
                file: file.into(),
                ..Span::default()
            },
            format!("cannot resolve {file}: {err}"),
        )
    })?;
    let mut graph = Graph::default();
    resolve(&mut graph, &path, &mut root, String::new())?;
    graph.dependencies.functions.extend(root.functions);
    root.functions = graph.dependencies.functions;
    root.types.extend(graph.dependencies.types);
    root.externs.extend(graph.dependencies.externs);
    Ok(root)
}

fn identity(path: &Path) -> std::io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let absolute = std::path::absolute(path)?;
            if let (Some(parent), Some(name)) = (absolute.parent(), absolute.file_name()) {
                match fs::canonicalize(parent) {
                    Ok(dir) => return Ok(dir.join(name)),
                    Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
                    Err(_) => {}
                }
            }
            Ok(absolute)
        }
        result => result,
    }
}

fn dependency(graph: &mut Graph, parent: &Path, at: &Token) -> Checked<Rc<Exports>> {
    let relative = &at.text;
    if relative.is_empty() || Path::new(relative).is_absolute() {
        return Err(error(&at.span, "expected relative module path"));
    }
    let mut path = parent.with_file_name(relative);
    if !relative.ends_with(".clot") {
        path.as_mut_os_string().push(".clot");
    }
    let path = identity(&path).map_err(|err| {
        error(
            &at.span,
            format!("cannot read module: {}: {err}", path.display()),
        )
    })?;
    if graph.active.contains(&path) {
        return Err(error(&at.span, format!("import cycle: {}", path.display())));
    }
    if let Some(exports) = graph.loaded.get(&path) {
        return Ok(exports.clone());
    }
    let file = path
        .to_str()
        .ok_or_else(|| error(&at.span, "expected UTF-8 module path"))?;
    let source = fs::read_to_string(&path)
        .map_err(|err| error(&at.span, format!("cannot read module: {file}: {err}")))?;
    let mut module = crate::parser::parse(file, &source)?;
    let prefix = format!("m{}:", graph.active.len() + graph.loaded.len());
    let exports = Rc::new(resolve(graph, &path, &mut module, prefix)?);
    graph.loaded.insert(path, exports.clone());
    graph.dependencies.functions.extend(module.functions);
    graph.dependencies.types.extend(module.types);
    graph.dependencies.externs.extend(module.externs);
    Ok(exports)
}

fn resolve(
    graph: &mut Graph,
    path: &Path,
    module: &mut Module,
    prefix: String,
) -> Checked<Exports> {
    implementation(path, module)?;
    if !prefix.is_empty() {
        module.tests.clear();
    }
    graph.active.insert(path.to_owned());
    let mut scope = Scope::default();
    let mut exports = Exports {
        prefix,
        names: BTreeSet::new(),
    };
    for decl in &module.types {
        declare(&mut scope, &mut exports, &decl.name, decl.public)?;
        if let TypeKind::Enum(variants) = &decl.kind {
            for (name, _) in variants {
                declare(&mut scope, &mut exports, name, decl.public)?;
            }
        }
    }
    let contracts: BTreeSet<_> = module
        .functions
        .iter()
        .filter(|f| f.body.is_none())
        .map(|f| &f.name.text)
        .collect();
    for function in &module.functions {
        if function.body.is_some() && contracts.contains(&function.name.text) {
            continue;
        }
        declare(&mut scope, &mut exports, &function.name, function.public)?;
    }
    if exports.prefix.is_empty() {
        graph.roots.extend(scope.names.keys().cloned());
    }
    for import in &module.imports {
        let target = dependency(graph, path, &import.path)?;
        let alias = &import.alias;
        if let Some(name) = alias.text.strip_prefix('.') {
            let key = exported(&target, name, &alias.span)?;
            if scope.aliases.contains_key(name)
                || scope.names.insert(name.to_owned(), key).is_some()
            {
                return Err(error(&alias.span, format!("duplicate name: {name}")));
            }
            continue;
        }
        if scope.names.contains_key(&alias.text)
            || scope.aliases.insert(alias.text.clone(), target).is_some()
        {
            return Err(error(
                &alias.span,
                format!("duplicate alias: {}", alias.text),
            ));
        }
    }
    names::qualify(module, &scope, &graph.roots)?;
    graph.active.remove(path);
    Ok(exports)
}

fn declare(scope: &mut Scope, exports: &mut Exports, name: &Token, public: bool) -> Checked<()> {
    let qualified = format!("{}{}", exports.prefix, name.text);
    if scope.names.insert(name.text.clone(), qualified).is_some() {
        return Err(error(&name.span, format!("duplicate name: {}", name.text)));
    }
    if public {
        exports.names.insert(name.text.clone());
    }
    Ok(())
}

fn exported(exports: &Exports, member: &str, span: &Span) -> Checked<String> {
    if !exports.names.contains(member) {
        return Err(error(span, format!("module does not export {member}")));
    }
    Ok(format!("{}{member}", exports.prefix))
}

fn implementation(path: &Path, module: &mut Module) -> Checked<()> {
    let Some(file) = path.to_str() else {
        return Err(error(&Span::default(), "expected UTF-8 module path"));
    };
    if let Some(base) = file.strip_suffix(".impl.clot") {
        return Err(error(
            &Span {
                file: file.into(),
                ..Span::default()
            },
            format!("use the contract module {base}.clot instead of {file}"),
        ));
    }
    let Some(contract) = module.functions.iter().find(|f| f.body.is_none()) else {
        return Ok(());
    };
    let Some(base) = file.strip_suffix(".clot") else {
        return Ok(());
    };
    let body = format!("{base}.impl.clot");
    let source = match fs::read_to_string(&body) {
        Ok(source) => source,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(error(
                &contract.name.span,
                format!("cannot read implementation: {body}: {err}"),
            ));
        }
    };
    let parsed = crate::parser::parse(&body, &source)?;
    module.imports.extend(parsed.imports);
    module.functions.extend(parsed.functions);
    module.types.extend(parsed.types);
    module.externs.extend(parsed.externs);
    module.tests.extend(parsed.tests);
    Ok(())
}

pub fn substitutions(module: &Module, test: &Test, runtime: &mut Runtime) -> Checked<()> {
    let mut blocked = BTreeSet::new();
    let mut overrides = BTreeMap::new();
    for statement in &test.body {
        let Kind::MockModule(alias, replacement, _) = &statement.kind else {
            continue;
        };
        for original in module.functions.iter().filter(|f| f.public) {
            let key = &original.name.text;
            let Some(name) = key.strip_prefix(&alias.text) else {
                continue;
            };
            if !blocked.insert(key.clone()) {
                return Err(error(&alias.span, "duplicate module mock"));
            }
            let Some(fake) = replacement else {
                continue;
            };
            let target = format!("{}{name}", fake.text);
            if key == &target {
                return Err(error(&fake.span, "cannot replace a module with itself"));
            }
            let Some(other) = module
                .functions
                .iter()
                .find(|f| f.public && f.name.text == target)
            else {
                return Err(error(
                    &fake.span,
                    format!("replacement missing function: {name}"),
                ));
            };
            if !compatible(original, other) {
                return Err(error(
                    &fake.span,
                    format!("incompatible replacement: {name}"),
                ));
            }
            overrides.insert(key.clone(), target);
        }
    }
    runtime.blocked = blocked;
    runtime.overrides = overrides;
    Ok(())
}

fn compatible(original: &Function, other: &Function) -> bool {
    fn result(f: &Function) -> &str {
        f.output.as_ref().map_or(&f.result, |ty| &ty.text)
    }
    result(original) == result(other)
        && original
            .params
            .iter()
            .map(|p| &p.ty.text)
            .eq(other.params.iter().map(|p| &p.ty.text))
}
