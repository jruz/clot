---
name: clot
description: Write, test, and debug Clot scripts and tasks.clot recipes. Use when editing .clot files, previewing command effects, or porting shell, Nushell, TypeScript, or Just workflows to Clot.
---

# Clot

Target published `clot` v0.3.0 unless the project requires another build. Check `command -v clot` and the project pin; v0.3.0 treats `--version` as a task name. In the Clot checkout, invoke `bin/clot` explicitly for unreleased `doc` and `diff`. A local pass alone does not establish release compatibility.

When porting commands, quote `"post-merge"` for v0.3.0 compatibility. Compare argument boundaries, stdout bytes, stderr and exit status on the target binary. See the [migration comparison](references/migration.md#compare-command-behavior) before relying on local fixes.

| Goal | Read |
| --- | --- |
| Parse JSON, transform lists, import modules, mock I/O | [Language and tests](references/language.md) |
| Expose tasks, inspect flags and effects, compare APIs | [CLI](references/cli.md) |
| Port an existing script, capture commands, verify parity | [Migration](references/migration.md) |

## Start with a standalone script

Save as `hello.clot`. The signature defines positional arguments. The last expression supplies the output; no explicit print is needed.

```clot
fn main(name: String) {
  ["Hello", name] | join ", "
}

test "greets by name" {
  assert main("Ada") == "Hello, Ada"
}
```

```sh
clot run hello.clot -- --help
clot test hello.clot
clot run hello.clot -- Ada
```

Expect one passing test and `Hello, Ada`. For a project command, use a `pub fn` in `tasks.clot` instead. Keep transformations separate from effects so tests can run offline. Inspect tests before running them and preview unfamiliar commands before execution.
