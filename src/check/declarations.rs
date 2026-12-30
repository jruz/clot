use super::*;

fn token(text: &str) -> Token {
    Token {
        text: text.into(),
        span: Span::default(),
    }
}

fn builtin(name: &str, fields: &[(&str, &str)]) -> TypeDecl {
    TypeDecl {
        public: false,
        name: token(name),
        kind: TypeKind::Record(
            fields
                .iter()
                .map(|(key, ty)| (token(key), token(ty)))
                .collect(),
        ),
    }
}

fn builtins() -> [TypeDecl; 4] {
    [
        builtin(
            "ProcessOutput",
            &[
                ("status", "Int"),
                ("stdout", "String"),
                ("stderr", "String"),
            ],
        ),
        builtin("HttpHeader", &[("name", "String"), ("value", "String")]),
        builtin(
            "HttpMetadata",
            &[("status", "String"), ("headers", "List<HttpHeader>")],
        ),
        builtin(
            "HttpResponse",
            &[
                ("status", "String"),
                ("headers", "List<HttpHeader>"),
                ("body", "String"),
            ],
        ),
    ]
}

pub(super) fn kind<'a>(ctx: &'a Context, ty: &str) -> Option<&'a TypeKind> {
    ctx.types
        .iter()
        .find(|t| t.name.text == ty)
        .map(|t| &t.kind)
}

pub(super) fn primitive(ty: &str) -> bool {
    matches!(ty, "String" | "Int" | "Number" | "Bool")
}

pub(super) fn known(ctx: &Context, id: &Token, mut ty: &str) -> Checked<()> {
    while let Some(item) = inner(ty, "List<").or_else(|| inner(ty, "Option<")) {
        ty = item;
    }
    if primitive(ty) || kind(ctx, ty).is_some() {
        return Ok(());
    }
    Err(error(&id.span, format!("undeclared type: {ty}")))
}

pub(super) fn collect<'a>(
    types: &'a mut Vec<TypeDecl>,
    functions: &[Function],
    externs: &'a [Token],
) -> Checked<Context<'a>> {
    let declared = types.len();
    let mut names = HashSet::new();
    for t in builtins() {
        names.insert(t.name.text.clone());
        types.push(t);
    }
    let mut ctx = Context {
        types,
        functions: HashMap::new(),
        variants: HashMap::new(),
        externs,
    };
    let mut commands = HashSet::new();
    for id in externs {
        if id.text.is_empty() || id.text.contains('\0') {
            return Err(error(&id.span, "invalid command name"));
        }
        if !commands.insert((&id.span.file, &id.text)) {
            return Err(error(&id.span, "duplicate extern"));
        }
    }
    for decl in ctx.types.iter().take(declared) {
        let id = &decl.name;
        if matches!(id.text.as_str(), "List" | "Result" | "Option") {
            return Err(error(&id.span, "reserved type name"));
        }
        if primitive(&id.text) || !names.insert(id.text.clone()) {
            return Err(error(&id.span, "duplicate type"));
        }
        match &decl.kind {
            TypeKind::Record(fields) => {
                let mut keys = HashSet::new();
                for (key, ty) in fields {
                    if !keys.insert(&key.text) {
                        return Err(error(&key.span, "duplicate field"));
                    }
                    known(&ctx, ty, &ty.text)?;
                }
            }
            TypeKind::Enum(tags) => {
                for (tag, payload) in tags {
                    if let Some(ty) = payload {
                        known(&ctx, ty, &ty.text)?;
                    }
                    let variant = (id.text.clone(), payload.as_ref().map(|t| t.text.clone()));
                    if ctx.variants.insert(tag.text.clone(), variant).is_some() {
                        return Err(error(&tag.span, "duplicate variant"));
                    }
                }
            }
            TypeKind::Newtype { ipv4: false } if id.text == "IpAddress" => {
                return Err(error(&id.span, "IpAddress requires where valid_ip"));
            }
            TypeKind::Newtype { .. } => {}
        }
    }
    for f in functions {
        let signature = signature(&ctx, f)?;
        if matches!(f.name.text.as_str(), "print" | "read_line")
            || ctx
                .functions
                .insert(f.name.text.clone(), signature)
                .is_some()
        {
            return Err(error(&f.name.span, "duplicate or reserved function"));
        }
    }
    Ok(ctx)
}

fn signature(ctx: &Context, f: &Function) -> Checked<Signature> {
    let mut names = HashSet::new();
    let mut shorts = HashSet::new();
    for (index, p) in f.params.iter().enumerate() {
        if !names.insert(&p.name.text) {
            return Err(error(&p.name.span, "duplicate parameter"));
        }
        if p.short.as_ref().is_some_and(|s| !shorts.insert(s)) {
            return Err(error(&p.name.span, "duplicate short flag"));
        }
        if p.rest && index + 1 != f.params.len() {
            return Err(error(&p.name.span, "rest argument must come last"));
        }
        if p.rest && p.ty.text != "List<String>" {
            return Err(error(&p.ty.span, "rest argument must be List<String>"));
        }
        known(ctx, &p.ty, &p.ty.text)?;
    }
    if f.raw
        && (f.name.text != "main" || !matches!(f.params.as_slice(), [Parameter { rest: true, .. }]))
    {
        return Err(error(
            &f.name.span,
            "raw requires fn main(...argv: List<String>)",
        ));
    }
    let result = if let Some(ty) = &f.output {
        known(ctx, ty, success(&ty.text).unwrap_or(&ty.text))?;
        Some(ty.text.clone())
    } else {
        None
    };
    Ok(Signature {
        params: f.params.iter().map(|p| p.ty.text.clone()).collect(),
        result,
    })
}
