use std/assert

const strategies = [
    {name: interpreter, argv: [./bin/clot run examples/dns.clot]}
    {name: bytecode, argv: [./bin/clot vm examples/dns.clot]}
    {name: tinycc, argv: [sh -ec './bin/clot examples/dns.clot > /tmp/clot.c; exec tcc -run /tmp/clot.c']}
    {name: gcc, argv: [sh -ec './bin/clot examples/dns.clot > /tmp/clot.c; gcc -O2 /tmp/clot.c -o /tmp/clot; exec /tmp/clot']}
    {name: prebuilt, argv: [tmp/prebuilt]}
]

def command [strategy: record]: nothing -> string {
    ($strategy.argv
        | each {|arg| $"'($arg)'" }
        | str join ' ')
}

def peak-rss [strategy: record]: nothing -> int {
    let answer = (open --raw tmp/nameserver
        | ^sandbox time --format %M --output tmp/rss ...$strategy.argv
        | str trim)
    assert equal $answer AdGuard $strategy.name
    open --raw tmp/rss | str trim | into int
}

def main []: nothing -> nothing {
    "100.64.0.1\n" | save --force tmp/nameserver
    ^sandbox ./bin/clot examples/dns.clot out> tmp/prebuilt.c
    ^sandbox cc -O2 tmp/prebuilt.c -o tmp/prebuilt
    let memory = ($strategies
        | each {|strategy| {strategy: $strategy.name, peak_kib: (peak-rss $strategy)} })
    let args = ($strategies
        | each {|strategy| [--command-name $strategy.name (command $strategy)] }
        | flatten)
    (^sandbox hyperfine --shell none --warmup 1 --runs 5
        --input tmp/nameserver --export-json tmp/execution.json ...$args)
    let report = ($memory
        | to json --raw
        | ^sandbox ./bin/clot run scripts/execution.clot)
    ($report
        | from json
        | update median_s {|row| $row.median_s * 1000 | math round --precision 3 }
        | rename --column {median_s: median_ms}
        | select strategy median_ms peak_kib
        | print)
}
