#!/bin/bash
# Checks `build.sh` directly: the sha and tag that a stamped build takes from the workspace
# status, the `versions.yaml` that it reads, and the sources that it rejects.
set -euo pipefail

: "${BUILD:?BUILD must be set}"
: "${SPHINX_BUILD:?SPHINX_BUILD must be set}"
: "${TAR:?TAR must be set}"

fail() {
    echo "FAIL: $1" >&2
    exit 1
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# The script writes relative to the directory it is run in.
BUILD="${PWD}/${BUILD}"
SPHINX_BUILD="${PWD}/${SPHINX_BUILD}"
TAR="${PWD}/${TAR}"
cd "$tmp"

mkdir -p "$tmp/tree1/sub" "$tmp/tree2/sub" "$tmp/out"
echo conf > "$tmp/conf.py"
echo one > "$tmp/tree1/sub/one.rst"
echo two > "$tmp/tree2/sub/two.rst"
printf 'f\tconf.py\t%s\n' "$tmp/conf.py" > "$tmp/base"

build () {
    local manifest="$1"
    shift
    "$BUILD" \
        --sphinx-build="$SPHINX_BUILD" \
        --manifest="$manifest" \
        --tar="$TAR" \
        --docs-base-url=https://docs \
        "$@"
}

# The build config in a tarball.
config () {
    "$TAR" -xOf "$1" ./_build.json
}

expect_config () {
    grep -qF -- "$2" <<<"$1" || fail "expected ${2} in the build config: ${1}"
}

expect_failure () {
    local message="$1" output
    shift
    if output=$("$@" 2>&1); then
        fail "expected a failure: ${message}"
    fi
    grep -qF -- "$message" <<<"$output" || fail "expected '${message}', got: ${output}"
}

# Directories can share directories, at the root too.
{
    cat "$tmp/base"
    printf 'd\t.\t%s\n' "$tmp/tree1"
    printf 'd\t.\t%s\n' "$tmp/tree2"
} > "$tmp/shared"
build "$tmp/shared" --out=out/shared.tar --version=1.2.0-dev
"$TAR" -tf out/shared.tar > "$tmp/list"
grep -qx './sub/one.rst' "$tmp/list" || fail "sub/one.rst is missing"
grep -qx './sub/two.rst' "$tmp/list" || fail "sub/two.rst is missing"

# Without a stamp there is no sha, whatever the workspace status.
printf 'BUILD_SCM_REVISION 0123456789abcdef\nBUILD_DOCS_TAG v1.2.0\n' > "$tmp/status"
build "$tmp/shared" --out=out/shared.tar --version=1.2.0-dev --status-file="$tmp/status"
built=$(config out/shared.tar)
expect_config "$built" '"version_string": "1.2.0-dev-UNKNOW"'
expect_config "$built" '"docker_image_tag_name": "v1.1-latest"'

# Nor from the environment.
BUILD_DOCS_SHA=0123456789abcdef BUILD_DOCS_TAG=v1.2.0 \
    build "$tmp/base" --out=out/unstamped.tar --version=1.2.0-dev
expect_config "$(config out/unstamped.tar)" '"version_string": "1.2.0-dev-UNKNOW"'

# A stamped build takes the sha from the workspace status.
printf 'BUILD_SCM_REVISION 0123456789abcdef\nBUILD_TIMESTAMP 1\n' > "$tmp/status"
build "$tmp/base" --out=out/stamped.tar --version=1.2.1-dev --stamp --status-file="$tmp/status"
built=$(config out/stamped.tar)
expect_config "$built" '"version_string": "1.2.1-dev-012345"'
expect_config "$built" '"blob_sha": "0123456789abcdef"'
expect_config "$built" '"docker_image_tag_name": "v1.2-latest"'

# In order of preference, and a given sha before any of them.
printf 'ENVOY_BUILD_SCM_REVISION fedcba9876543210\n' > "$tmp/status2"
build "$tmp/base" --out=out/preferred.tar --version=1.2.1-dev --stamp \
      --status-file="$tmp/status" --status-file="$tmp/status2"
expect_config "$(config out/preferred.tar)" '"blob_sha": "fedcba9876543210"'
build "$tmp/base" --out=out/given.tar --version=1.2.1-dev --stamp \
      --status-file="$tmp/status" --build-sha=aaaaaaaaaaaa
expect_config "$(config out/given.tar)" '"blob_sha": "aaaaaaaaaaaa"'

# With the `STABLE_` prefix before without, for the sha and for the tag.
printf 'STABLE_BUILD_SCM_REVISION cccccccccccc\n' > "$tmp/stable"
build "$tmp/base" --out=out/stable.tar --version=1.2.1-dev --stamp \
      --status-file="$tmp/status" --status-file="$tmp/stable"
expect_config "$(config out/stable.tar)" '"blob_sha": "cccccccccccc"'
build "$tmp/base" --out=out/stable.tar --version=1.2.1-dev --stamp \
      --status-file="$tmp/status2" --status-file="$tmp/stable"
expect_config "$(config out/stable.tar)" '"blob_sha": "fedcba9876543210"'
printf 'STABLE_BUILD_DOCS_TAG v9.9.8\n' > "$tmp/stable"
printf 'BUILD_DOCS_TAG v9.9.9\n' > "$tmp/volatile"
expect_failure "Given git tag does not match the VERSION file content: v9.9.8 vs v1.2.1-dev" \
    build "$tmp/base" --out=out/tag.tar --version=1.2.1-dev --stamp \
    --status-file="$tmp/volatile" --status-file="$tmp/stable"

# Or else from the environment.
BUILD_SCM_REVISION=bbbbbbbbbbbb \
    build "$tmp/base" --out=out/env.tar --version=1.2.1-dev --stamp --status-file="$tmp/status2"
expect_config "$(config out/env.tar)" '"blob_sha": "fedcba9876543210"'
BUILD_SCM_REVISION=bbbbbbbbbbbb \
    build "$tmp/base" --out=out/env.tar --version=1.2.1-dev --stamp
expect_config "$(config out/env.tar)" '"blob_sha": "bbbbbbbbbbbb"'
# The workspace status before the environment, whichever the key.
BUILD_DOCS_SHA=eeeeeeeeeeee \
    build "$tmp/base" --out=out/env.tar --version=1.2.1-dev --stamp --status-file="$tmp/status"
expect_config "$(config out/env.tar)" '"blob_sha": "0123456789abcdef"'

# A sha is written to the build config as it is.
expect_failure "control character in the sha, the tag or the docs URL" \
    build "$tmp/base" --out=out/control.tar --version=1.2.1-dev --build-sha=$'ab\tcd'

# Numbers are not padded.
expect_failure "unrecognized version: 1.08.0-dev" \
    build "$tmp/base" --out=out/padded.tar --version=1.08.0-dev

# And the tag, which must then be the version.
printf 'BUILD_DOCS_TAG v9.9.9\n' > "$tmp/status"
expect_failure "Given git tag does not match the VERSION file content: v9.9.9 vs v1.2.1-dev" \
    build "$tmp/base" --out=out/tag.tar --version=1.2.1-dev --stamp --status-file="$tmp/status"

# `versions.yaml` with either quotes, and comments.
printf "# versions\n'1.0': \"1.0.4\"\n\"1.1\": 1.1.2  # latest\n" > "$tmp/versions.yaml"
{
    cat "$tmp/base"
    printf 'f\tversions.yaml\t%s\n' "$tmp/versions.yaml"
} > "$tmp/versions"
build "$tmp/versions" --out=out/versions.tar --version=1.2.0-dev
built=$(config out/versions.tar)
expect_config "$built" '"v1.0": ["https://docs/v1.0.4", "inventories/v1.0/objects.inv"]'
expect_config "$built" '"v1.1": ["https://docs/v1.1.2", "inventories/v1.1/objects.inv"]'

printf '1.0: [1.0.4]\n' > "$tmp/versions.yaml"
expect_failure "unrecognized line in versions.yaml" \
    build "$tmp/versions" --out=out/versions.tar --version=1.2.0-dev

# A path that is provided twice: by two files, by a directory and a file, and by two directories.
{
    cat "$tmp/base"
    printf 'f\tconf.py\t%s\n' "$tmp/conf.py"
} > "$tmp/twice"
expect_failure "source path is provided more than once: conf.py" \
    build "$tmp/twice" --out=out/twice.tar --version=1.2.0-dev

{
    cat "$tmp/base"
    printf 'f\tgenerated/sub/one.rst\t%s\n' "$tmp/conf.py"
    printf 'd\tgenerated\t%s\n' "$tmp/tree1"
} > "$tmp/twice"
expect_failure "source path is provided more than once: generated/sub/one.rst" \
    build "$tmp/twice" --out=out/twice.tar --version=1.2.0-dev

{
    cat "$tmp/base"
    printf 'd\t.\t%s\n' "$tmp/tree1"
    printf 'd\t.\t%s\n' "$tmp/tree1"
} > "$tmp/twice"
expect_failure "source path is provided more than once: sub/one.rst" \
    build "$tmp/twice" --out=out/twice.tar --version=1.2.0-dev

# A tarball with a symlink, which could be to anything.
mkdir -p "$tmp/linked/sub"
echo secret > "$tmp/secret"
ln -s "$tmp/secret" "$tmp/linked/sub/link.rst"
"$TAR" -cf "$tmp/linked.tar" -C "$tmp/linked" .
{
    cat "$tmp/base"
    printf 't\tarchived\t%s\n' "$tmp/linked.tar"
} > "$tmp/links"
expect_failure "in archive ${tmp}/linked.tar: sub/link.rst" \
    build "$tmp/links" --out=out/links.tar --version=1.2.0-dev

# And one without, the directories of which are read only (as those of a tree artifact).
rm "$tmp/linked/sub/link.rst"
echo linked > "$tmp/linked/sub/plain.rst"
chmod 0555 "$tmp/linked/sub"
"$TAR" -cf "$tmp/linked.tar" -C "$tmp/linked" .
build "$tmp/links" --out=out/links.tar --version=1.2.0-dev
"$TAR" -tf out/links.tar > "$tmp/list"
grep -qx './archived/sub/plain.rst' "$tmp/list" || fail "archived/sub/plain.rst is missing"
chmod 0755 "$tmp/linked/sub"

# A file under a file.
{
    cat "$tmp/base"
    printf 'f\tconf.py/under.rst\t%s\n' "$tmp/conf.py"
} > "$tmp/under"
expect_failure "source path is under a file: conf.py/under.rst" \
    build "$tmp/under" --out=out/under.tar --version=1.2.0-dev

# A path outside of the source directory.
printf 'f\t../conf.py\t%s\n' "$tmp/conf.py" > "$tmp/outside"
expect_failure "invalid source path: ../conf.py" \
    build "$tmp/outside" --out=out/outside.tar --version=1.2.0-dev

# Nothing is left behind.
[[ -z "$(find out -name '*.work')" ]] || fail "work directories left behind"

echo "PASS"
