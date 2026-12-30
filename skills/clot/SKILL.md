---
name: clot
description: Write, test, and debug Clot scripts and tasks.clot recipes. Use when editing .clot files, previewing command effects, or porting shell, Nushell, TypeScript, or Just workflows to Clot.
---

# Clot

These references target Clot 0.4.0+dev. Respect the project’s pinned version. Check `command -v clot` and `clot --version`. When upgrading, [compare command behavior](references/migration.md#compare-command-behavior) on the target binary.

| Goal                                                                                                                              | Read                                         |
| --------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| Parse JSON, extract regex groups, import modules, mock I/O                                                                        | [Language and tests](references/language.md) |
| Expose tasks, forward arguments, explain diagnostics, inspect the call graph, preview effects, inspect APIs with `doc` and `diff` | [CLI](references/cli.md)                     |
| Port an existing script, scope child commands, capture output or inherit a terminal, verify parity                                | [Migration](references/migration.md)         |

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
clot hello.clot Ada
```

Expect one passing test and `Hello, Ada`. To run `./hello.clot Ada`, put `#!/usr/bin/env clot` on the first line and run `chmod +x hello.clot`.

For a project command, use a `pub fn` in `tasks.clot` instead. Keep transformations separate from effects so tests can run offline. Inspect tests before running them and preview unfamiliar commands before execution.
