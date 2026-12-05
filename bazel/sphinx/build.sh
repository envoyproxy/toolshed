#!/usr/bin/env bash

# Builds Sphinx docs for the `sphinx_html` rule (`//sphinx:sphinx.bzl`), in a single action:
#
#   1. populate a source directory from a manifest of the Sphinx sources
#   2. derive the Envoy docs build config (version, release level, sha/tag, ...)
#   3. run `sphinx-build`
#   4. write the generated docs to a reproducible (optionally compressed) tarball
#
# With `--sources-only` (the `sphinx_sources_tar` rule) the tarball is of the source directory.
#
# Usage:
#
#   build.sh [options] [-- <sphinx-build args>]
#
# Manifest lines are tab-separated: `<kind>\t<path in source directory>\t<path>`, for a file (`f`),
# or for the contents of a directory (`d`) or of a tarball (`t`). The root of the source directory
# is `.`.

set -euo pipefail

BUILDER=html
BUILD_SHA=
COMPRESSOR=
COMPRESSOR_ARGS=()
DOCS_BASE_URL=
DOCS_TAG=
JOBS=auto
MANIFEST=
OUT=
SOURCES_ONLY=
SPHINX_BUILD=
STAMP=
STATUS_FILES=()
TAR=
VERSION=
VERSION_FILE=

# The mtime of everything in the tarball (2000-01-01, as `pkg_tar`).
MTIME=200001010000

fail () {
    echo "ERROR: $1" >&2
    exit 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --builder=*) BUILDER="${1#*=}" ;;
        --build-sha=*) BUILD_SHA="${1#*=}" ;;
        --compressor=*) COMPRESSOR="${1#*=}" ;;
        --compressor-arg=*) COMPRESSOR_ARGS+=("${1#*=}") ;;
        --docs-base-url=*) DOCS_BASE_URL="${1#*=}" ;;
        --docs-tag=*) DOCS_TAG="${1#*=}" ;;
        --jobs=*) JOBS="${1#*=}" ;;
        --manifest=*) MANIFEST="${1#*=}" ;;
        --out=*) OUT="${1#*=}" ;;
        --sources-only) SOURCES_ONLY=1 ;;
        --sphinx-build=*) SPHINX_BUILD="${1#*=}" ;;
        --stamp) STAMP=1 ;;
        --status-file=*) STATUS_FILES+=("${1#*=}") ;;
        --tar=*) TAR="${1#*=}" ;;
        --version=*) VERSION="${1#*=}" ;;
        --version-file=*) VERSION_FILE="${1#*=}" ;;
        --) shift; break ;;
        *) fail "unrecognized argument: $1" ;;
    esac
    shift
done

[[ -n "$MANIFEST" ]] || fail "--manifest must be set"
[[ -n "$OUT" ]] || fail "--out must be set"
[[ -n "$TAR" ]] || fail "--tar must be set"
if [[ -z "$SOURCES_ONLY" ]]; then
    [[ -n "$SPHINX_BUILD" ]] || fail "--sphinx-build must be set"
    [[ -n "$VERSION" || -n "$VERSION_FILE" ]] || fail "one of --version or --version-file must be set"
fi

# Sphinx evaluates `conf.py` from the source directory, so any path it is given must be absolute.
WORK="${PWD}/${OUT}.work"
SRC_DIR="${WORK}/src"
OUT_DIR="${WORK}/${BUILDER}"
BUILD_CONFIG="${WORK}/build.json"

# What a tarball provides can be read only.
cleanup () {
    [[ ! -e "$WORK" ]] || chmod -R u+rwX "$WORK" 2>/dev/null || true
    rm -rf "$WORK"
}

cleanup
mkdir -p "$SRC_DIR"
trap cleanup EXIT


#############################################################################
# sources
#############################################################################

# The directory in the source directory for a path in it.
target_dir () {
    local dest="$1"
    if [[ "$dest" == . ]]; then
        echo "$SRC_DIR"
        return
    fi
    check_dest "$dest"
    echo "${SRC_DIR}/${dest}"
}

check_dest () {
    [[ -n "$1" ]] || fail "source without a path"
    case "/$1/" in
        */../*|*/./*|*//*) fail "invalid source path: $1" ;;
    esac
}

# Adds the contents of a directory, which can share directories with what is there, but not files.
merge_dir () {
    local src="$1" dest="$2" target file
    target="$(target_dir "$dest")"
    mkdir -p "$target" || fail "source path is under a file: ${dest}"
    while IFS= read -r file; do
        if [[ -e "${target}/${file}" ]]; then
            file="${dest}/${file#./}"
            fail "source path is provided more than once: ${file#./}"
        fi
    done < <(cd -- "$src" && find -L . ! -type d)
    cp -RL -- "${src}/." "${target}/" \
        || fail "source path is provided as a file and as a directory, in: ${dest}"
    chmod -R u+w "$target"
}

populate_dirs () {
    local kind dest src
    while IFS=$'\t' read -r kind dest src || [[ -n "$kind" ]]; do
        [[ "$kind" == d ]] || continue
        merge_dir "$src" "$dest"
    done < "$MANIFEST"
}

populate_archives () {
    local kind dest src other archive="${WORK}/archive"
    while IFS=$'\t' read -r kind dest src || [[ -n "$kind" ]]; do
        [[ "$kind" == t ]] || continue
        rm -rf "$archive"
        mkdir -p "$archive"
        "$TAR" -xf "$src" -C "$archive"
        chmod -R u+rwX "$archive"
        # Only files and directories: a link is followed when the contents are added, and could
        # be to anything.
        other="$(find "$archive" ! -type f ! -type d -print -quit)"
        if [[ -n "$other" ]]; then
            fail "not a file or a directory (\`tar -h\` follows symlinks) in archive ${src}: ${other#"${archive}/"}"
        fi
        merge_dir "$archive" "$dest"
    done < "$MANIFEST"
    rm -rf "$archive"
}

populate_files () {
    local kind dest src target dir
    while IFS=$'\t' read -r kind dest src || [[ -n "$kind" ]]; do
        [[ "$kind" == f ]] || continue
        check_dest "$dest"
        target="${SRC_DIR}/${dest}"
        [[ ! -e "$target" ]] || fail "source path is provided more than once: $dest"
        dir="${target%/*}"
        [[ -d "$dir" ]] || mkdir -p "$dir" || fail "source path is under a file: ${dest}"
        cp -L -- "$src" "$target"
    done < "$MANIFEST"
}

# Directories (tree artifacts) and tarballs first, so a file landing on a path that one of them
# provides is caught.
populate_dirs
populate_archives
populate_files


#############################################################################
# tarball
#############################################################################

# Reproducible: sorted, owned by root, with a fixed mtime, and with the modes of the owner for
# all (so the executable bit of a file is kept).
write_tar () {
    local dir="$1"
    chmod -R u=rwX,go=rX "$dir"
    find "$dir" -exec env TZ=UTC touch -h -t "$MTIME" {} +
    (cd "$dir" && find . | LC_ALL=C sort) > "${WORK}/files"
    if [[ -n "$COMPRESSOR" ]]; then
        create_tar "$dir" | "$COMPRESSOR" ${COMPRESSOR_ARGS[@]+"${COMPRESSOR_ARGS[@]}"} > "$OUT"
    else
        create_tar "$dir" > "$OUT"
    fi
}

create_tar () {
    "$TAR" --create --file - --no-recursion \
           --no-xattrs --no-acls --no-fflags --no-mac-metadata \
           --uid 0 --gid 0 --uname root --gname root \
           -C "$1" -T "${WORK}/files"
}

if [[ -n "$SOURCES_ONLY" ]]; then
    write_tar "$SRC_DIR"
    exit 0
fi


#############################################################################
# build config
#############################################################################

if [[ -z "$VERSION" ]]; then
    VERSION="$(tr -d '[:space:]' < "$VERSION_FILE")"
fi
NUMBER_RE="(0|[1-9][0-9]*)"
[[ "$VERSION" =~ ^${NUMBER_RE}\.${NUMBER_RE}\.${NUMBER_RE}(-dev)?$ ]] || fail "unrecognized version: $VERSION"

# The value of the first of the keys that the workspace status (`<key> <value>` lines) has, or
# else of the first that the environment has.
stamp_value () {
    local key file status_key status_value
    for key in "$@"; do
        for file in ${STATUS_FILES[@]+"${STATUS_FILES[@]}"}; do
            while read -r status_key status_value || [[ -n "$status_key" ]]; do
                if [[ "$status_key" == "$key" && -n "$status_value" ]]; then
                    printf '%s\n' "$status_value"
                    return
                fi
            done < "$file"
        done
    done
    for key in "$@"; do
        if [[ -n "${!key:-}" ]]; then
            printf '%s\n' "${!key}"
            return
        fi
    done
}

# Only stamped builds fall back to the workspace status, and then to the environment. A key with
# the `STABLE_` prefix is preferred: Bazel only rebuilds for a change to the stable status.
if [[ -n "$STAMP" ]]; then
    if [[ -z "$BUILD_SHA" ]]; then
        BUILD_SHA="$(stamp_value STABLE_BUILD_DOCS_SHA BUILD_DOCS_SHA \
                                 STABLE_ENVOY_BUILD_SCM_REVISION ENVOY_BUILD_SCM_REVISION \
                                 STABLE_BUILD_SCM_REVISION BUILD_SCM_REVISION)"
    fi
    if [[ -z "$DOCS_TAG" ]]; then
        DOCS_TAG="$(stamp_value STABLE_BUILD_DOCS_TAG BUILD_DOCS_TAG)"
    fi
fi
BUILD_SHA="${BUILD_SHA:-UNKNOWN}"

# These are written to the build config as they are.
for value in "$BUILD_SHA" "$DOCS_TAG" "$DOCS_BASE_URL"; do
    [[ "$value" != *[[:cntrl:]]* ]] || fail "control character in the sha, the tag or the docs URL"
done

IS_DEV=
if [[ "$VERSION" == *-dev ]]; then
    IS_DEV=1
fi
if [[ -z "$DOCS_TAG" && -z "$IS_DEV" ]]; then
    DOCS_TAG="v${VERSION}"
fi

if [[ -n "$DOCS_TAG" ]]; then
    RELEASE_LEVEL=tagged
    BLOB_SHA="$DOCS_TAG"
    VERSION_STRING="tag-${DOCS_TAG}"
else
    RELEASE_LEVEL=pre-release
    BLOB_SHA="$BUILD_SHA"
    VERSION_STRING="${VERSION}-${BUILD_SHA:0:6}"
fi

# The image of the last release: a new minor's dev version is not released yet.
IFS=. read -r MAJOR MINOR MICRO <<< "${VERSION%-dev}"
if [[ -n "$IS_DEV" && "$MICRO" == 0 ]]; then
    MINOR=$((MINOR - 1))
fi
DOCKER_IMAGE_TAG_NAME="v${MAJOR}.${MINOR}-latest"

check_tagged () {
    local minor_version version_history
    if [[ "v${VERSION}" != "$DOCS_TAG" ]]; then
        fail "Given git tag does not match the VERSION file content: ${DOCS_TAG} vs v${VERSION}"
    fi
    minor_version="${DOCS_TAG%.*}"
    version_history="${SRC_DIR}/version_history/${minor_version}/${DOCS_TAG}.rst"
    [[ -f "$version_history" ]] || fail "Version history file not found for ${DOCS_TAG}: ${version_history}"
    if ! grep -qF -- "$VERSION" "$version_history"; then
        fail "Git tag (${VERSION}) not found in version_history/${minor_version}/${DOCS_TAG}.rst"
    fi
}

if [[ "$RELEASE_LEVEL" == tagged ]]; then
    check_tagged
fi

json_string () {
    local string="$1"
    string="${string//\\/\\\\}"
    string="${string//\"/\\\"}"
    printf '"%s"' "$string"
}

# Maps the versions in the sources' `versions.yaml` (`"<minor>": <version>`) to their published
# docs and their inventory in the sources.
# A minor version and its version, either of which can be quoted, and an optional comment.
VERSIONS_RE="^[\"']?([0-9]+\.[0-9]+)[\"']?:[[:space:]]*[\"']?([0-9]+\.[0-9]+\.[0-9]+)[\"']?[[:space:]]*(#.*)?\$"

intersphinx_mapping () {
    local versions="${SRC_DIR}/versions.yaml" line minor url sep=""
    printf '{'
    if [[ -f "$versions" ]]; then
        while IFS= read -r line || [[ -n "$line" ]]; do
            if [[ "$line" =~ ^[[:space:]]*(#.*)?$ ]]; then
                continue
            fi
            if [[ ! "$line" =~ $VERSIONS_RE ]]; then
                fail "unrecognized line in versions.yaml: $line"
            fi
            minor="${BASH_REMATCH[1]}"
            url="$(json_string "${DOCS_BASE_URL}/v${BASH_REMATCH[2]}")"
            printf '%s"v%s": [%s, "inventories/v%s/objects.inv"]' "$sep" "$minor" "$url" "$minor"
            sep=", "
        done < "$versions"
    fi
    printf '}'
}

INTERSPHINX_MAPPING="$(intersphinx_mapping)"

# JSON is YAML: `conf.py` and the extensions load this (`ENVOY_DOCS_BUILD_CONFIG`) as YAML.
{
    printf '{\n'
    printf '  "version_string": %s,\n' "$(json_string "$VERSION_STRING")"
    printf '  "release_level": %s,\n' "$(json_string "$RELEASE_LEVEL")"
    printf '  "blob_sha": %s,\n' "$(json_string "$BLOB_SHA")"
    printf '  "version_number": %s,\n' "$(json_string "$VERSION")"
    printf '  "docker_image_tag_name": %s,\n' "$(json_string "$DOCKER_IMAGE_TAG_NAME")"
    # For the `validated-code-block`s of `envoy.docs.sphinx_runner`: config is not validated.
    printf '  "skip_validation": "true",\n'
    printf '  "intersphinx_mapping": %s\n' "$INTERSPHINX_MAPPING"
    printf '}\n'
} > "$BUILD_CONFIG"
export ENVOY_DOCS_BUILD_CONFIG="$BUILD_CONFIG"


#############################################################################
# build
#############################################################################

"$SPHINX_BUILD" \
    -W \
    --keep-going \
    --color \
    -j "$JOBS" \
    -b "$BUILDER" \
    -d "${WORK}/doctrees" \
    "$@" \
    "$SRC_DIR" \
    "$OUT_DIR"

write_tar "$OUT_DIR"
