# Port a script without changing its contract

Record the original invocation, working directory, required environment **names**, input format, output streams, exit status and side effects. Keep the original in place. Start with a scratch copy and non-sensitive fixtures. If the original mutates state, derive expected behavior from source or recorded outputs rather than running it.

## Compare command behavior

`clot FILE` now runs the script. If a build step expects C source on stdout, use `clot emit-c FILE` instead. For script arguments, use `clot FILE ARGS...` or `clot run FILE -- ARGS...`.

| Probe                                  | v0.3.0                          | v0.4.0                                       |
| -------------------------------------- | ------------------------------- | -------------------------------------------- |
| Bare `post-merge` in a command         | Two arguments: `post`, `-merge` | One argument: `post-merge`                   |
| Final value `""`                       | One newline                     | Zero bytes                                   |
| Successful command in a pipeline       | Drops child stderr              | Forwards child stderr separately from stdout |
| Uncaught command failure with status 7 | Clot exits 1                    | Clot exits 7                                 |

For compatibility with v0.3.0, write `git hook run "post-merge"`. To check argument boundaries without running a hook, save this as `args.clot`:

```clot
extern printf

fn main() {
  printf "<%s>" post-merge -n --show-current
}
```

Run `clot args.clot` on v0.4.0. Expect `<post-merge><-n><--show-current>`.

## Choose how to run a command

Declare the executable with `extern` and pass one string per argument.

- Use `exec(argv)` to transform successful stdout. Clot forwards stderr separately.
- Read a named environment variable with `env("HOME")?`. Grant it with `clot --allow-env HOME FILE` or `#!/usr/bin/env -S clot --allow-env HOME`. Repeat the flag for each key.
- Use `pid()` for the current process ID. Use `is_terminal("stdout")` to select interactive output. It also accepts `stdin` and `stderr`.
- Read `terminal_event()?` on a terminal to handle keys, focus, clicks, scrolling and resizing. Wrap input in a function and mock it in tests. Terminal reads are unavailable in parallel jobs.
- End an event handler with a direct call to itself to reuse the current frame. The call can be the final expression in a `match` arm. Non-tail recursion still has a depth limit.
- Use ASCII escapes such as `"\x00"` for NUL and `"\x1f"` for a unit separator.
- Use `http_post_response(url, body, headers, 10000)?` to inspect non-2xx statuses. The timeout is in milliseconds. The status field is a string. Transport failures still propagate.
- Spread lists with `["git", "log", ...args]` to keep empty arguments intact.
- Use `fn main(...args: List<String>) raw` for proxies that handle their own help. The script receives even leading `--help` and `--`.
- Use `inherit_status(argv)` to inherit the terminal and return the child exit code as an integer. Pipe it to `exit` for a transparent proxy. Use `write_stdout(text)` for output without a newline.
- Use `script_path()` for the resolved entry script. Read an optional granted key with `env_optional("KEY")?`. Missing keys return None; denied access remains an error.
- Use `http_request(method, url, body, headers, 10000)?` for GET, POST, PUT, PATCH or DELETE. Mock the literal method before the URL in tests.
- Quote exact executable names such as `extern "ssh-add"`. Declare absolute paths separately.
- Pipe `output.stderr | eprint` to write verbatim. Use `output.status | exit` for a status from 0 to 255.
- Pipe a string list through `unique` to retain the first occurrence of each value. Pipe any list through `length` for an `Int` count.
- Put `//` help after each parameter on its own line. Check `clot FILE --help` before forwarding rest arguments.
- Use `capture(argv)` to inspect `stdout`, `stderr` and `status` without forwarding stderr or propagating the child’s exit code.
- Use `inherit(argv)` for interactive programs. The child uses the caller’s stdin, stdout and stderr directly. Like `exec`, it returns `Result<String>`, but success yields `""` because the child already wrote its output. An uncaught failure preserves the exit code and can add a Clot diagnostic.

Save as `listen.clot` and run `clot listen.clot` in a terminal. Type a line, press Enter, then Ctrl-D on an empty line to finish. The same command previews, mocks and test permissions apply as for `exec`.

```clot
extern cat

fn main() {
  inherit(["cat"])
}
```

## Scope a child command

Run this from a project with an `examples` directory:

```clot
extern printenv

fn main() {
  exec(["printenv", "MODE"], "examples", ["MODE=preview"]) | trim
}
```

Expect `preview`. For `exec`, `capture` and `inherit`, append a working directory and optionally a list of `NAME=VALUE` overrides to the argv argument. Use `""` for the current directory. To supply stdin, use `capture_in(argv, dir, input)` or `capture_in(argv, dir, input, overrides)`. Only this child sees the changes. The same command permissions apply.

## Map the original interface

| Source pattern                                           | Clot starting point                                                     |
| -------------------------------------------------------- | ----------------------------------------------------------------------- |
| Shell positional parameter or TypeScript argument parser | Typed `main` parameters; compare generated help with the original flags |
| Just recipe                                              | Public task; call private helpers for shared steps                      |
| Nushell records or TypeScript JSON                       | Define a record type and decode into it before filtering or mapping     |
| Shell pipeline                                           | Use value pipelines for data; keep process boundaries explicit          |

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
2. Compare stdout, stderr and status separately on safe fixtures on the target version. Include a missing required argument and a path containing spaces. Distinguish invalid input from a valid empty result.
3. For writes or external services, compare the planned targets and argument lists without executing them. Report untested effects, altered flags, output differences and unsupported behavior as gaps. Do not silently substitute defaults or switch callers on partial parity.
