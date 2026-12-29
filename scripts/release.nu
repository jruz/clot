use lib/targets.nu [ARTIFACT MANIFEST valid-version release-manifest]

def release-version []: nothing -> string {
    let version = ($env.CI_COMMIT_TAG | str substring 1..)
    if $env.CI_PIPELINE_EVENT != 'tag' or $env.CI_COMMIT_TAG != $"v($version)" or not (valid-version $version) {
        print --stderr 'A Woodpecker tag event for vMAJOR.MINOR.PATCH is required'
        exit 1
    }
    $version
}

def "main package" []: nothing -> nothing {
    let version = (release-version)
    ^just check
    ^just package $version
}

def "main publish" []: nothing -> nothing {
    let version = (release-version)
    if (open $MANIFEST) != (release-manifest $version) {
        print --stderr 'Rebuild the package for this release tag before publishing'
        exit 1
    }
    (^gh release create $env.CI_COMMIT_TAG
        --repo $env.CI_REPO
        --verify-tag
        --generate-notes
        $ARTIFACT $MANIFEST)
}

def main []: nothing -> string {
    help main
}
