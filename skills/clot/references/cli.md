# Tasks and CLI inspection

## Project tasks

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

The CLI exposes `show_label` as `show-label`. Pass `name` positionally and the Boolean switch by name. Expect `label: green`. Inside the function, match on `verbose` without the dashes.

## Standalone scripts

Use `clot FILE ARGS...` or `clot run FILE -- ARGS...`. Pass script flags directly with the first form, for example `clot first.clot --file hello.clot`. With `#!/usr/bin/env clot` on line one and execute permission, use `./first.clot --file hello.clot`. `clot fmt FILE` prints formatted source with the shebang and imports intact.

Put preview options **before** the task or `run`. With [echo.clot](migration.md):

```sh
clot --dry-run run echo.clot -- green
clot --json --effects run echo.clot -- green
```

Look for the external command and stdout effect. Review conditional effects too. Clot cannot see inside external programs. Neither preview is a sandbox. Unlike a preview, `--confirm` can proceed to execution.

## Persistent calls

Use `clot worker FILE FUNCTION` for a pure public function. Write one JSON request per line. Each request gets one reply. The limit is 1 MiB per line.

For `pub fn label(name: String) -> String { name }`, send `{"id":1,"args":["Ada"]}`. Expect `{"id":1,"result":"Ada"}`. Send `{"cancel":1}` to cancel an outstanding call. Use `--serial` for synchronous calls without cancellation.

## Forward trailing arguments

Save as `args.clot`:

```clot
fn main(...args: List<String>) {
  args | join ", "
}
```

Both `clot args.clot --short -b` and `clot run args.clot -- --short -b` print `--short, -b`. The final parameter must be `...name: List<String>` to opt in. Once it receives a value (even an unknown flag), it takes the entire remaining argument list. Put the wrapper’s own flags first. Ordinary signatures still reject unknown flags.

## Check a directory

```sh
clot fmt --check src
clot check src
clot check --changed src --json
clot check tasks.clot --json
clot explain E007
clot test src --coverage
```

Each command accepts a file or walks a directory recursively for `.clot` files, skipping `.git`. Formatting checks report paths without rewriting files. `check` validates scripts without running them. With `--json`, `check` writes a versioned `diagnostics` array to stdout and still exits nonzero on errors. Use the reported `path` and `range` when available (zero-based UTF-8 bytes, one-based lines and columns, exclusive end). Pass the `code` to `clot explain` for guidance.

`check --changed [PATH]` checks the current directory when PATH is omitted. It shares successful body checks under `XDG_CACHE_HOME` (otherwise `~/.cache`) but compares each root with its last successful incremental check in this working directory. `--json` adds `changes` with `affected`, `removed`, `reaching_tests` and a `reused` body count. Body edits affect their recursive group; changed interfaces and effects also affect callers. Reaching tests are listed, not run. Add `--strict` to require implementations; omit `--changed` for a clean check.

Directory tests skip files without tests but fail if the entire tree has none. Omit the path to invoke a project task named `check` or `test`.

## Document and compare APIs

Use [names.clot](language.md) for the documentation examples. For the comparison, supply the old and new files in that order:

```sh
clot doc names.clot --search names --json
clot doc names.clot --check --coverage
clot doc names.clot --html
clot doc names.clot --test
clot diff before.clot after.clot
clot graph tasks.clot --json
```

`clot graph` lists linked functions without running them. Each `path::name` definition has direct `dependencies`, reverse `callers`, and individual `calls`. Check `unknown` before treating a function with no dependencies as a pure leaf. Offsets are file-local UTF-8 bytes, from `fn` to just after the closing brace.

Use `clot context tasks.clot tasks.clot::build --json` for bounded source and edges. Replace `context` with `inspect`, `dependencies`, `callers` or `impact` to narrow the response. Use `clot effects FILE --json` to inspect inferred capabilities and `clot fingerprint FILE --json` to distinguish interface and body edits.

Use a bodyless `pub fn` to check a client before its implementation exists. Supply the matching definition in the sibling `.impl.clot` file before strict checking or execution. Declare `needs {}` to require purity.

Use `clot merge base.clot ours.clot theirs.clot` to preview a three-way merge by function name. All three files resolve imports relative to `ours.clot`. Review stdout and check stderr for contract changes and affected callers. Overlapping edits and changes outside functions require manual resolution. Add `--apply` to update only `ours.clot` after a strict check.

By default, `clot doc` reads `tasks.clot`. Search public functions and `main` by signature, type or description. Check for missing descriptions with `--check`; `--coverage` counts documented functions. HTML goes to stdout. `--test` executes inline tests. Review the suggested version bump against actual behavior: a signature comparison cannot prove output parity. Use `clot diff before.clot after.clot --json` for machine-readable changes and the bump suggestion.
