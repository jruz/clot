benchmark-prepare: compiler-build
    sandbox ./bin/clot run scripts/programs.clot

[private]
benchmark-compilers: benchmark-prepare
    rm -rf tmp/bench
    mkdir -p tmp/bench/ocaml tmp/bench/rust tmp/bench/blood
    cp -R ../ocaml/src tmp/bench/ocaml/
    cp -R ../rust/src ../rust/Cargo.toml ../rust/Cargo.lock tmp/bench/rust/
    cp -R compiler tmp/bench/blood/
    sandbox ./bin/clot run scripts/compilers.clot

compiler-compare: benchmark-compilers
    sandbox ./bin/clot run scripts/compare.clot

execution-compare: benchmark-compilers
    sandbox ./bin/clot run scripts/compare-execution.clot

execution-bench: compiler-build
    sandbox ./bin/clot run scripts/execution.clot
