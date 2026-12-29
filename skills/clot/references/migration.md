# Port a script without changing its contract

Record the original invocation, working directory, required environment **names**, input format, output streams, exit status and side effects. Keep the original in place. Start with a scratch copy and non-sensitive fixtures. If the original mutates state, derive expected behavior from source or recorded outputs rather than running it.

## Preserve command arguments

Quote hyphenated values: `git hook run "post-merge"`. An unquoted `post-merge` can become two arguments.

Mock the executable with `mock git => "checked"`. Count calls to its Clot wrapper with `assert called checks() == 1`.

Check output byte for byte. Returning `""` can emit a newline. A command pipeline can drop stderr on success or turn a child exit code of 7 into 1. Use `capture` to inspect all three channels before deciding whether the port is equivalent.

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
