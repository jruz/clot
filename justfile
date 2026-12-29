import '.just/bench.just'
import '.just/release.just'

mod worktrees '.just/worktrees.just'

[positional-arguments]
clot-run file *args:
    just compiler-build
    ./bin/clot run "$@"

setup:
    mkdir -p bin tmp

[working-directory('compiler')]
compiler-build: setup
    blood build --release -o ../bin/clot

compiler-static:
    just setup
    nix build --out-link tmp/release
    install -m755 tmp/release/bin/clot bin/clot-musl

ci-check:
    just check
    just package 0.0.0

[working-directory('compiler')]
fix:
    blood lint --fix
    just just-fmt-fix

check: just-fmt-check blood-check

[working-directory('compiler')]
blood-check:
    blood check
    blood lint

[working-directory('compiler')]
blood-test:
    blood test

test:
    just compiler-build
    just blood-test
    ./bin/clot run scripts/test.clot

just-fmt-check:
    just \
        --fmt \
        --check \
        --unstable

just-fmt-fix:
    just --fmt --unstable
