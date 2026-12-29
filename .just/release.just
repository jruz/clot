release_version := '(0|[1-9][0-9]*)([.](0|[1-9][0-9]*)){2}'
release_tag := '^v' + release_version + '$'
release_asset := 'clot-linux-x86_64'
release_binary := 'target/dist' / release_asset
release_manifest := 'target/dist/release.json'
version_error := 'Expected a release version in major.minor.patch format'
platform_error := 'Build on x86_64-linux for the pinned Blood image'
action_error := 'Use just release package or just release publish'
tag_error := 'A Woodpecker tag event for vMAJOR.MINOR.PATCH is required'
static_check := '''
    test("file format elf64-x86-64") and
    (test("^\\s*(INTERP|NEEDED)\\s"; "m") | not)
'''
manifest_check := '''
    ($hash | length == 44) and . == [{
      version: $version,
      platforms: {"x86_64-linux": {
        asset: $asset,
        hash: ("sha256-" + $hash),
        runtimeLibraries: []
      }}
    }]
'''

package VERSION:
    @{{ assert(VERSION =~ ('^' + release_version + '$'), version_error) }}
    @{{ assert(arch() + '-' + os() == 'x86_64-linux', platform_error) }}
    just compiler-static
    ./bin/clot-musl run scripts/artifact.clot -- --version {{ quote(VERSION) }}
    just verify-package {{ quote(VERSION) }}

[private]
verify-package VERSION:
    headers=$(objdump --private-headers {{ release_binary }}) && \
        printf '%s\n' "$headers" | jq -Res {{ quote(static_check) }} \
        || { echo 'Expected a static x86-64 Linux binary' >&2; exit 1; }
    hash=$(openssl dgst -sha256 -binary {{ release_binary }} \
        | openssl base64 -A) && \
        jq -es \
            --arg version {{ quote(VERSION) }} \
            --arg hash "$hash" \
            --arg asset '{{ release_asset }}' \
            {{ quote(manifest_check) }} {{ release_manifest }} \
        || { echo 'Rebuild the package for this version' >&2; exit 1; }

release ACTION:
    @{{ assert(ACTION =~ '^(package|publish)$', action_error) }}
    just release-{{ quote(ACTION) }}

[private]
release-tag:
    @{{ assert(env('CI_PIPELINE_EVENT') == 'tag', tag_error) }}
    @{{ assert(env('CI_COMMIT_TAG') =~ release_tag, tag_error) }}

[private]
release-package:
    just release-tag
    just check
    just package "${CI_COMMIT_TAG#v}"

[private]
release-publish:
    just release-tag
    just verify-package "${CI_COMMIT_TAG#v}"
    gh release create "$CI_COMMIT_TAG" \
        --repo "$CI_REPO" \
        --verify-tag \
        --generate-notes \
        {{ release_binary }} {{ release_manifest }}
