use std/assert

def summarize [result: record]: nothing -> record {
    let times = $result.times | sort
    {
        command: $result.command
        median_ms: ($result.median * 1000 | math round --precision 3)
        p95_ms: ($times.28 * 1000 | math round --precision 3)
    }
}

def build-spec [host: string]: nothing -> record {
    match $host {
        ocaml => {
            source: [src]
            entry: src/clot.ml
            build: 'make -f src/compiler.mk'
            prepare: "sh -ec 'rm -rf tmp bin; mkdir tmp bin'"
        }
        rust => {
            source: [src Cargo.toml Cargo.lock]
            entry: src/main.rs
            build: 'cargo build --offline --release'
            prepare: 'rm -rf target'
        }
        blood => {
            source: [compiler]
            entry: src/clot.blood
            build: 'blood build --release -o ../bin/clot'
            prepare: 'rm -f ../bin/clot'
        }
    }
}

def measure-build [host: string]: nothing -> table {
    let spec = build-spec $host
    let dir = ^mktemp --directory tmp/build.XXXXXXXX
    for path in $spec.source {
        cp --recursive $path $dir
    }
    let path = if $host == blood { 'compiler' } else { '.' }
    let workdir = $"/app/($dir)/($path)"
    mkdir ($dir | path join bin) ($dir | path join tmp)
    let edit = $"sh -c 'echo >> ($spec.entry)'"
    (^sandbox --workdir $workdir -- hyperfine --warmup 5 --runs 30 --shell none
        --export-json /app/tmp/build.json
        --prepare $spec.prepare --prepare $edit
        --command-name clean $spec.build --command-name edit $spec.build)
    rm --recursive $dir
    (open tmp/build.json
        | get results
        | each {|result| summarize $result })
}

def check-rejection [source: string]: nothing -> nothing {
    $source | save --force tmp/invalid.clot
    let result = ^sandbox ./bin/clot tmp/invalid.clot | complete
    assert not equal $result.exit_code 0
    assert equal $result.stdout ''
    assert ($result.stderr | str contains 'invalid.clot:')
}

def check-compiler [tree: path]: nothing -> nothing {
    cd $tree
    let source = open --raw examples/dns.clot
    check-rejection ($source | str replace 'Other => "Other"' '')
    check-rejection ($source | str replace 'label | print' 'classify | print')
    check-rejection ($source | str replace 'fn main()' 'fn main(')
    let typed = open --raw ../main/examples/typed-dns.clot
    check-rejection ($typed | str replace '100.64.0.2' '999.64.0.2')
    ($typed
        | str replace '100.64.0.2' '192.0.2.1'
        | save --force tmp/changed.clot)
    ^sandbox ./bin/clot tmp/changed.clot out> tmp/changed.c
    ^sandbox cc -std=c11 -O2 tmp/changed.c -o tmp/changed
    assert equal ("192.0.2.1\n" | ^sandbox sh -c tmp/changed | str trim) AdGuard
    assert equal ("100.64.0.2\n" | ^sandbox sh -c tmp/changed | str trim) Other
    let invalid = "invalid\n" | ^sandbox sh -c tmp/changed | complete
    assert not equal $invalid.exit_code 0
    assert equal (open --raw examples/ip-info.clot) (open --raw ../main/examples/ip-info.clot)
    ^sandbox ./bin/clot test examples/ip-info.clot
}

def measure [tree: path]: nothing -> table {
    if $tree != '../main' {
        cp --force tmp/large.clot tmp/input ($tree | path join tmp)
    }
    cd $tree
    ^sandbox ./bin/clot examples/dns.clot out> tmp/dns.c
    ^sandbox cc -std=c11 -O2 tmp/dns.c -o tmp/dns
    assert equal ("100.64.0.2\n" | ^sandbox sh -c tmp/dns | str trim) AdGuard
    (^sandbox hyperfine --warmup 5 --runs 30 --shell none
        --input tmp/input --export-json tmp/measure.json
        './bin/clot examples/dns.clot'
        './bin/clot tmp/large.clot'
        'cc -std=c11 -O2 tmp/dns.c -o tmp/dns'
        'tmp/dns')
    ^sandbox time --format 'Peak RSS (KiB): %M' ./bin/clot tmp/large.clot out> tmp/large.c
    (open tmp/measure.json
        | get results
        | each {|result| summarize $result }
        | append (measure-build (if $tree == '../main' { 'blood' } else { $tree | path basename })))
}

def main []: nothing -> nothing {
    ^just benchmark-prepare
    let trees = [../ocaml ../rust ../main]
    for tree in $trees {
        check-compiler $tree
    }
    for tree in $trees {
        print $tree
        print (measure $tree)
    }
}
