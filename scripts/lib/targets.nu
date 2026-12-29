export const TARGET = {os: linux, arch: x86_64}
export const SYSTEM = $"($TARGET.arch)-($TARGET.os)"
export const ASSET = $"clot-($TARGET.os)-($TARGET.arch)"
export const DIST_DIR = 'target/dist'
export const ARTIFACT = ($DIST_DIR | path join $ASSET)
export const MANIFEST = ($DIST_DIR | path join release.json)

export def valid-version [version: string]: nothing -> bool {
    $version =~ '^(0|[1-9][0-9]*)[.](0|[1-9][0-9]*)[.](0|[1-9][0-9]*)$'
}

def require-static []: nothing -> nothing {
    let headers = (^sandbox sh -c 'objdump --private-headers "$1"' sh $ARTIFACT)
    if $headers !~ 'file format elf64-x86-64' or $headers =~ '(?m)^\s*(INTERP|NEEDED)\s' {
        error make {msg: 'Release requires a static x86-64 Linux executable'}
    }
}

export def release-manifest [version: string]: nothing -> record {
    require-static
    let hash = (open --raw $ARTIFACT
        | hash sha256 --binary
        | encode base64)
    let platform = {
        asset: $ASSET
        hash: $"sha256-($hash)"
        runtimeLibraries: []
    }
    {version: $version, platforms: {$SYSTEM: $platform}}
}
