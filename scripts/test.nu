use std/assert

def build [path: string]: nothing -> nothing {
    let source = ^sandbox ./bin/clot $path
    $source | save --force tmp/dns.c
    ^sandbox cc -std=c11 -pedantic-errors -O2 tmp/dns.c -o tmp/dns
}

def classify [input: string, label: string]: nothing -> nothing {
    let result = ($input | ^sandbox sh -c 'exec tmp/dns' | complete)
    assert equal $result.exit_code 0
    assert equal $result.stdout $"($label)\n"
}

def reject [source: string, diagnostic: string]: nothing -> nothing {
    $source | save --force tmp/error.clot
    let result = (^sandbox ./bin/clot tmp/error.clot | complete)
    assert not equal $result.exit_code 0
    assert equal $result.stdout ''
    assert ($result.stderr =~ '^tmp/error\.clot:[1-9]\d*:[1-9]\d*: ')
    assert ($result.stderr | str contains $diagnostic) $result.stderr
}

build examples/dns.clot
classify "100.64.0.2\n" AdGuard
classify "192.0.2.77\n" Other

let dns = open --raw examples/dns.clot
let compact = ($dns | str replace --all --regex '\s+' ' ')
$compact | save --force tmp/format.clot
for pass in 1..2 {
    let formatted = (^sandbox ./bin/clot fmt tmp/format.clot | complete)
    assert equal $formatted.exit_code 0 $formatted.stderr
    assert equal $formatted.stdout $dns
    $formatted.stdout | save --force tmp/format.clot
}
($dns | str replace '=> Other' 'Other') | save --force tmp/format.clot
let malformed = (^sandbox ./bin/clot fmt tmp/format.clot | complete)
assert not equal $malformed.exit_code 0
assert equal $malformed.stdout ''
assert ($malformed.stderr | str contains "expected '=>'\n    _ Other\n      ^") $malformed.stderr
rm tmp/format.clot
reject ($dns | str replace '| classify' '| clasify') 'functions accepting String: classify'
reject ($dns | str replace 'Other => "Other"' '') "add 'Other => ...' returning String"
reject ($dns | str replace '| classify ' '') 'expected Provider, found String'

let typed = (['newtype IpAddress(String) where valid_ip' $dns]
    | str join "\n"
    | str replace 'ip: String' 'ip: IpAddress'
    | str replace 'read_line()' 'IpAddress.parse(read_line())?'
    | str replace '100.64.0.2' '255.0.0.1')
$typed | save --force tmp/typed.clot
build tmp/typed.clot
classify "255.0.0.1\r\n" AdGuard
classify '203.0.113.8' Other
for bad in ['256.1.1.1' '01.2.3.4' '1.2.3' '1.2.3.4.' 'bad'] {
    let result = ($bad | ^sandbox sh -c 'exec tmp/dns' | complete)
    assert not equal $result.exit_code 0
    assert equal $result.stdout ''
}

let literal = ($typed | str replace 'IpAddress.parse(read_line())?' 'IpAddress("100.64.0.1")')
$literal | save --force tmp/literal.clot
build tmp/literal.clot
classify '' AdGuard
reject ($literal | str replace 'IpAddress("100.64.0.1")' 'IpAddress("256.1.1.1")') 'invalid IPv4'
reject ($typed | str replace '255.0.0.1' '0.1.2.03') '0 to 255 without leading zeros'
reject ($typed | str replace 'Other => "Other"' '') 'missing match arm: Other'
reject ($typed | str replace '_ => Other' '') 'missing match arm: _'
reject ($typed | str replace 'IpAddress.parse(read_line())?' 'read_line()') 'expected IpAddress'
reject ($typed | str replace 'match ip' 'match stranger') "expected 'ip'"
rm tmp/dns tmp/dns.c tmp/typed.clot tmp/literal.clot tmp/error.clot

let tests = ^sandbox ./bin/clot test examples/ip-info.clot
assert ($tests | str contains '7 passed, 0 failed')

let script = open --raw examples/ip-info.clot
let file = 'tmp/script.clot'
($script | str replace 'extern curl' '') | save --force $file
let undeclared = (^sandbox ./bin/clot test $file | complete)
assert not equal $undeclared.exit_code 0
assert equal $undeclared.stdout ''
assert ($undeclared.stderr | str contains 'undeclared command: curl') $undeclared.stderr

($script | str replace 'info.city == "Berlin"' 'info.city == "Paris"') | save --force $file
let failed = (^sandbox ./bin/clot test $file | complete)
assert not equal $failed.exit_code 0
assert ($failed.stderr =~ '^tmp/script\.clot:\d+:3: assertion failed') $failed.stderr
assert ($failed.stdout | str contains 'FAIL decodes location')

'extern printf
fn text() -> Result<String> { printf "%s" "hello; echo unexpected" }
fn proxy() -> Result<String> { text() }
test "mocked" {
  mock printf => "fake"
  assert proxy()? == "fake"
}
test "real" {
  assert proxy()? == "hello; echo unexpected"
}' | save --force $file
let blocked = (^sandbox ./bin/clot test $file | complete)
assert not equal $blocked.exit_code 0
assert ($blocked.stdout | str contains '1 passed, 1 failed')
assert ($blocked.stderr | str contains 'unmocked command: printf') $blocked.stderr
let allowed = ^sandbox ./bin/clot test $file --allow printf
assert ($allowed | str contains '2 passed, 0 failed')
rm $file
