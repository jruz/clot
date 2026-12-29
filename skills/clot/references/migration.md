# Port a script without changing its contract

Record the original invocation, working directory, required environment **names**, input format, output streams, exit status and side effects. Keep the original in place. Start with a scratch copy and non-sensitive fixtures. If the original mutates state, derive expected behavior from source or recorded outputs rather than running it.

## Compare command behavior

| Probe | Published `clot` v0.3.0 | Checkout `bin/clot` |
| --- | --- | --- |
| Bare `post-merge` in a command | Two arguments: `post`, `-merge` | One argument: `post-merge` |
| Final value `""` | One newline | Zero bytes |
| Successful command in a pipeline | Drops child stderr | Forwards child stderr separately from stdout |
| Uncaught command failure with status 7 | Clot exits 1 | Clot exits 7 |

For both builds, write `git hook run "post-merge"`. To check argument boundaries without running a hook, save this as `args.clot`:

```clot
extern printf

fn main() {
  printf "<%s>" post-merge -n --show-current
}
```

Run `clot run args.clot` and `bin/clot run args.clot` from the checkout. Expect `<post><-merge><-n><--show-current>` and `<post-merge><-n><--show-current>` respectively. Quote `"post-merge"` and both should print the second line.

Use `capture` when the script must decide how to handle a failure. Both builds return `stdout`, `stderr` and `status` as fields without forwarding stderr or exiting with the child’s status. An uncaught failure can add a Clot diagnostic even when the exit code matches.

| Source pattern | Clot starting point |
| --- | --- |
| Shell positional parameter or TypeScript argument parser | Typed `main` parameters; compare generated help with the original flags |
| Just recipe | Public task; call private helpers for shared steps |
| Nushell records or TypeScript JSON | Define a record type and decode into it before filtering or mapping |
| Shell pipeline | Use value pipelines for data; keep process boundaries explicit |

## Replace shell interpolation with arguments

To port a command that prints a literal argument, save this as `echo.clot`:

```clot
extern printf

fn main(value: String) {
  let output = capture(["printf", "%s", value])
  match output.status == 0 {
    true => output.stdout,
    false => output.stderr | fail
  }
}
```

Declare the executable with `extern`. Pass one string per argument to `capture`. Keep the format constant so spaces and percent signs in the value remain data. Inspect the child status before consuming stdout. Here a nonzero status becomes a Clot failure with the child's stderr; this does not preserve an arbitrary numeric exit code.

```sh
clot --dry-run run echo.clot -- green
clot run echo.clot -- "two words"
```

Expect `two words`. Check trailing newlines separately before replacing a byte-sensitive command. Avoid adding `trim` unless whitespace is insignificant.

## Check parity before switching callers

1. Test pure transformations with ordinary, empty and malformed inputs. For file, network or process dependencies, isolate the operation in a module and [mock the call](language.md). Assert arguments and call counts, including zero on skipped branches.
2. Compare stdout, stderr and status separately on safe fixtures with published `clot`. Include a missing required argument and a path containing spaces. Distinguish invalid input from a valid empty result.
3. For writes or external services, compare the planned targets and argument lists without executing them. Report untested effects, altered flags, output differences and unsupported behavior as gaps. Do not silently substitute defaults or switch callers on partial parity.
