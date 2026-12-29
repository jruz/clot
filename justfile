mod worktrees '.just/worktrees.just'

benchmark-prepare:
    just clot-run scripts/programs.clot

[positional-arguments]
clot-run file *args:
    just compiler-build
    sandbox ./bin/clot run "$@"

compiler-compare:
    nu scripts/compare.nu

execution-compare:
    nu scripts/compare-execution.nu

setup:
    mkdir -p bin tmp

compiler-build:
    just setup
    sandbox --workdir /app/compiler -- blood build --release -o ../bin/clot

compiler-static:
    just setup
    sandbox --workdir /app/compiler -- blood build --release \
        --target x86_64-unknown-linux-musl -o ../bin/clot-musl

ci-check:
    just check
    just package 0.0.0

[positional-arguments]
package version:
    nu scripts/build.nu "$1"

[positional-arguments]
release +ARGS:
    nu scripts/release.nu "$@"

execution-bench:
    just compiler-build
    nu scripts/execution.nu

fix:
    sandbox --workdir /app/compiler -- blood lint --fix
    just just-fmt-fix

nushell-lint:
    nu -c 'for f in (glob scripts/**/*.nu) { nu-check --debug $f }'

check:
    just nushell-lint
    just just-fmt-check
    sandbox --workdir /app/compiler -- blood check
    sandbox --workdir /app/compiler -- blood lint

blood-test:
    sandbox --workdir /app/compiler -- blood test

test:
    just compiler-build
    just blood-test
    nu scripts/test.nu

just-fmt-check:
    just \
        --fmt \
        --check \
        --unstable

just-fmt-fix:
    just --fmt --unstable
