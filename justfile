import '.just/bench.just'
import '.just/release.just'

mod worktrees '.just/worktrees.just'

[positional-arguments]
clot-run file *args:
    just compiler-build
    sandbox ./bin/clot run "$@"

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

fix:
    sandbox --workdir /app/compiler -- blood lint --fix
    just just-fmt-fix

check:
    just just-fmt-check
    sandbox --workdir /app/compiler -- blood check
    sandbox --workdir /app/compiler -- blood lint

blood-test:
    sandbox --workdir /app/compiler -- blood test

test:
    just compiler-build
    just blood-test
    sandbox ./bin/clot run scripts/test.clot

just-fmt-check:
    just \
        --fmt \
        --check \
        --unstable

just-fmt-fix:
    just --fmt --unstable
