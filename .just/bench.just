benchmark-prepare: compiler-build
    ./bin/clot run scripts/programs.clot

[private]
benchmark-compilers: benchmark-prepare
    rm -rf tmp/bench
    mkdir -p tmp/bench/ocaml tmp/bench/rust tmp/bench/blood
    cp -R ../ocaml/src tmp/bench/ocaml/
    cp -R ../rust/src ../rust/Cargo.toml ../rust/Cargo.lock tmp/bench/rust/
    cp -R compiler tmp/bench/blood/
    nix develop .#bench --command sandbox ./bin/clot run scripts/compilers.clot

compiler-compare: benchmark-compilers
    nix develop .#bench --command sandbox ./bin/clot run scripts/compare.clot

execution-compare: benchmark-compilers
    nix develop .#bench --command sandbox ./bin/clot run scripts/compare-execution.clot

execution-bench: compiler-build
    LC_ALL=C ./bin/clot run scripts/execution.clot
