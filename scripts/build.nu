use lib/targets.nu [SYSTEM ASSET ARTIFACT DIST_DIR MANIFEST valid-version release-manifest]

def main [
    version: string
]: nothing -> nothing {
    if not (valid-version $version) {
        print --stderr 'Expected a release version in major.minor.patch format'
        exit 1
    }
    let host = $"($nu.os-info.arch)-($nu.os-info.name)"
    if $host != $SYSTEM {
        print --stderr $"Build on ($SYSTEM); the pinned Blood image does not support ($host)"
        exit 1
    }

    ^just compiler-static
    mkdir $DIST_DIR
    let manifest = (^sandbox --network none -- ./bin/clot-musl run scripts/artifact.clot --
        --source bin/clot-musl --destination $ARTIFACT --version $version --asset $ASSET
        | from json)
    if $manifest != (release-manifest $version) {
        error make {msg: 'Clot manifest does not match the static release artifact'}
    }
    print $"Runtime libraries: ($manifest.platforms | get $SYSTEM | get runtimeLibraries | to json --raw)"
    ($manifest
        | to json --indent 2
        | $"($in)(char newline)"
        | save --force $MANIFEST)
    print $ARTIFACT
}
