release_version := '(0|[1-9][0-9]*)([.](0|[1-9][0-9]*)){2}'
release_asset := 'clot-linux-x86_64'
release_binary := 'target/dist' / release_asset
release_manifest := 'target/dist/release.json'

package version:
    @{{ assert(version =~ ('^' + release_version + '$'), 'Expected a release version in major.minor.patch format') }}
    @{{ assert(arch() + '-' + os() == 'x86_64-linux', 'Build on x86_64-linux for the pinned Blood image') }}
    just compiler-static
    sandbox --network none -- ./bin/clot-musl run scripts/artifact.clot -- --version {{ quote(version) }}
    just verify-package {{ quote(version) }}

[private]
verify-package version:
    headers=$(sandbox --network none -- sh -c 'objdump --private-headers {{ release_binary }}') && \
        printf '%s\n' "$headers" | jq -Res 'test("file format elf64-x86-64") and (test("^\\s*(INTERP|NEEDED)\\s"; "m") | not)' \
        || { echo 'Release requires a static x86-64 Linux executable' >&2; exit 1; }
    hash=$(openssl dgst -sha256 -binary {{ release_binary }} | openssl base64 -A) && \
        jq -es --arg version {{ quote(version) }} --arg hash "$hash" --arg asset '{{ release_asset }}' \
        '($hash | length == 44) and . == [{version: $version, platforms: {"x86_64-linux": {asset: $asset, hash: ("sha256-" + $hash), runtimeLibraries: []} } }]' {{ release_manifest }} \
        || { echo 'Rebuild the package for this release version before publishing' >&2; exit 1; }

release action:
    @{{ assert(action =~ '^(package|publish)$', 'Use just release package or just release publish') }}
    just release-{{ quote(action) }}

[private]
release-tag:
    @{{ assert(env('CI_PIPELINE_EVENT') + ':' + env('CI_COMMIT_TAG') =~ ('^tag:v' + release_version + '$'), 'A Woodpecker tag event for vMAJOR.MINOR.PATCH is required') }}

[private]
release-package: release-tag
    just check
    just package "${CI_COMMIT_TAG#v}"

[private]
release-publish: release-tag
    just verify-package "${CI_COMMIT_TAG#v}"
    gh release create "$CI_COMMIT_TAG" --repo "$CI_REPO" --verify-tag --generate-notes {{ release_binary }} {{ release_manifest }}
