# Clot

Clot is a statically typed shell language for scripts and project tasks. Pipe typed values between functions, preview external commands before running them, and mock those commands in the same file.

## Install

Choose Homebrew or Nix on Linux or macOS:

```sh
brew install --cask jruz/tap/clot
```

```sh
nix shell github:jruz/clot
```

## Try it

Save this as `report.clot`:

```clot
extern git

fn branch() -> Result<String> {
  git branch --show-current | trim
}

fn main() {
  branch()
}

test "reports the current branch" {
  mock git => "preview\n"
  assert branch()? == "preview"
}
```

Run the test without calling Git. Then preview the command and run it inside a repository:

```sh
clot test report.clot
clot --dry-run run report.clot
clot run report.clot
```

## Explore

- [Language guide](docs/index.html)
- [Runnable examples](examples/)
- [Project tasks](tasks.clot)
- [Clot skill for coding agents](skills/clot/SKILL.md)
