# Tasks and CLI inspection

## Published v0.3.0 and local builds

Save as `tasks.clot` in a scratch project. Keep helpers private. Use `///` above public functions to supply help text.

```clot
/// Show a label, optionally with its category.
pub fn show_label(name: String, --verbose: Bool) -> String {
  match verbose {
    true => ["label", name] | join ": ",
    false => name
  }
}
```

```sh
clot --list
clot --help
clot show-label green --verbose
```

The CLI exposes `show_label` as `show-label`. Pass `name` positionally and the Boolean switch by name. Expect `label: green`. Inside the function, match on `verbose` without the dashes. Unlike a task, a standalone script takes its arguments after `clot run FILE --`.

Put preview options **before** the task or `run`. With [echo.clot](migration.md):

```sh
clot --dry-run run echo.clot -- green
clot --json --effects run echo.clot -- green
```

Look for the external command and stdout effect. Review conditional effects too. Clot cannot see inside external programs. Neither preview is a sandbox. Unlike a preview, `--confirm` can proceed to execution.

## Unreleased: checkout bin/clot only

Check the local build with `bin/clot --version`. Its [command and output behavior](migration.md#compare-command-behavior) also differs from published v0.3.0.

From the Clot repository root, substitute paths to your files:

```sh
bin/clot doc names.clot --search names --json
bin/clot doc names.clot --check --coverage
bin/clot doc names.clot --html
bin/clot doc names.clot --test
bin/clot diff before.clot after.clot
```

Search public signatures by name or type. Check for missing descriptions with `--check`; `--coverage` counts documented functions. HTML goes to stdout. `--test` executes inline tests. Review the suggested version bump against actual behavior: a signature comparison cannot prove output parity. On v0.3.0, `doc` and `diff` are task names, not built-ins.
