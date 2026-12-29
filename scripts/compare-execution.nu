use std/assert
use programs.nu prepare-programs

const hosts = [ocaml rust blood]
const modes = [run vm]

def prepare [host: string]: nothing -> nothing {
    let root = if $host == blood { '.' } else { $"../($host)" }
    let target = $"tmp/clot-($host)"
    ^just --justfile ($root | path join justfile) compiler-build
    cp --force ($root | path join bin clot) $target
}

def compare-format [host: string]: nothing -> nothing {
    let exe = $"tmp/clot-($host)"
    let input = open --raw examples/typed-dns.clot
    ($input
        | str replace --all --regex '\s+' ' '
        | str replace --all ' | ' '|'
        | save --force tmp/compact.clot)
    ^sandbox sh -c $"exec ($exe) fmt tmp/compact.clot" out> tmp/formatted.clot
    ^sandbox sh -c $"exec ($exe) fmt tmp/formatted.clot" out> tmp/second.clot
    let first = open --raw tmp/formatted.clot
    assert equal $first (open --raw tmp/second.clot)
    assert equal $first $input
    print $"($host): stable formatting matches typed-dns.clot"
}

def compare-errors []: nothing -> nothing {
    let source = open --raw examples/typed-dns.clot
    for change in [
        ['| classify' '| clasify']
        ['| label' '| classify']
        ['Other => "Other"' '']
        ['100.64.0.2' '999.64.0.2']
        ['fn main()' 'fn main(']
    ] {
        ($source
            | str replace $change.0 $change.1
            | save --force tmp/mistake.clot)
        for host in $hosts {
            let result = (^sandbox sh -c $"exec tmp/clot-($host) run tmp/mistake.clot" | complete)
            assert not equal $result.exit_code 0
            assert equal $result.stdout ''
            print $"($host): ($result.stderr)"
        }
    }
}

def commands []: nothing -> list<string> {
    ($hosts
        | each {|host|
            $modes | each {|mode|
                [examples/dns.clot tmp/large.clot] | each {|file|
                    $"tmp/clot-($host) ($mode) ($file)"
                }
            } | flatten
        }
        | flatten)
}

def measure []: nothing -> nothing {
    let cases = commands
    (^sandbox hyperfine --shell none --warmup 1 --runs 5
        --input tmp/input --export-json tmp/execution.json ...$cases)
    (open tmp/execution.json
        | get results
        | each {|result|
            let args = $result.command | split row ' '
            let output = (open --raw tmp/input
                | ^sandbox time --format %M --output tmp/rss ...$args
                | str trim)
            assert equal $output AdGuard
            {
                command: $result.command
                median_us: ($result.median * 1_000_000 | math round)
                peak_kib: (open --raw tmp/rss | str trim | into int)
            }
        }
        | to tsv
        | print)
}

def main []: nothing -> nothing {
    mkdir tmp
    prepare-programs
    for host in $hosts {
        prepare $host
        compare-format $host
        for mode in $modes {
            let label = ("192.0.2.1\n"
                | ^sandbox sh -c $"exec tmp/clot-($host) ($mode) tmp/formatted.clot"
                | str trim)
            assert equal $label Other
        }
    }
    compare-errors
    measure
}
