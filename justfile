import '.just/bench.just'
import '.just/release.just'

mod worktrees '.just/worktrees.just'

[positional-arguments]
clot-run FILE *ARGS:
    just compiler-build
    ./bin/clot run "$@"

setup:
    mkdir -p bin tmp

[working-directory('compiler')]
compiler-build:
    just setup
    blood build --release -o ../bin/clot

install:
    just compiler-build
    mkdir --parents "$HOME/.local/bin"
    test ! -e "$HOME/.local/bin/clot" || test -L "$HOME/.local/bin/clot"
    ln --symbolic \
        --force \
        --no-target-directory \
        "$PWD/bin/clot" "$HOME/.local/bin/clot"

compiler-static:
    just setup
    nix build --out-link tmp/release
    install -m755 tmp/release/bin/clot bin/clot-musl

ci-check:
    just check
    just test
    just grammar-check
    just package 0.0.0

[working-directory('compiler')]
fix:
    blood lint --fix
    just just-fmt-fix

check:
    just just-fmt-check
    just blood-check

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
    ./bin/clot test examples/ip-info.clot --coverage
    ./bin/clot test examples/readiness.clot --coverage

[working-directory('tree-sitter-clot')]
grammar-build:
    tree-sitter generate --js-runtime native --abi 15

[working-directory('tree-sitter-clot')]
grammar-check:
    just grammar-build
    tree-sitter parse --quiet \
        ../examples/*.clot \
        ../examples/readiness/*.clot \
        ../scripts/*.clot
    tree-sitter query queries/highlights.scm \
        ../examples/readiness.clot > /dev/null
    tree-sitter query queries/locals.scm \
        ../examples/readiness.clot > /dev/null
    tree-sitter query queries/tags.scm \
        ../examples/readiness.clot > /dev/null

just-fmt-check:
    just \
        --fmt \
        --check \
        --unstable

just-fmt-fix:
    just --fmt --unstable
