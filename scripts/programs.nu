export def prepare-programs []: nothing -> nothing {
    let source = open --raw examples/dns.clot
    let classify = ($source
        | split row 'fn label'
        | first
        | split row 'fn classify'
        | last)
    let functions = (1..997
        | each {|id| $"fn classify($id)($classify)" }
        | str join)
    ($source
        | str replace 'fn main' ($functions + 'fn main')
        | save --force tmp/large.clot)
    "100.64.0.2\n" | save --force tmp/input
}
