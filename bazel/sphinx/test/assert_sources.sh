#!/bin/bash
# Checks a `sphinx_sources_tar` tarball: the Sphinx source directory, and nothing else.
set -euo pipefail

: "${TAR:?TAR must be set}"
: "${TARBALL:?TARBALL must be set}"

fail() {
    echo "FAIL: $1" >&2
    exit 1
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

"$TAR" -tf "$TARBALL" >"$tmp/list"
cat "$tmp/list"
diff -u - "$tmp/list" <<'EXPECTED' || fail "unexpected entries"
./
./api/
./api/more.rst
./archived/
./archived/more.rst
./conf.py
./generated/
./generated/extra/
./generated/extra/more.rst
./generated/sub/
./generated/sub/gen.rst
./generated/top.rst
./index.rst
./made/
./made/made.rst
./sub/
./sub/gen.rst
./top.rst
./version_history/
./version_history/v1.2/
./version_history/v1.2/v1.2.3.rst
./versions.yaml
EXPECTED

"$TAR" -tvf "$TARBALL" >"$tmp/long"
if grep -Ev -- '^[-d][-rwx]{9} +[0-9]+ +root +root .* 2000 \./' "$tmp/long"; then
    fail "entries not owned by root, or without the fixed mtime"
fi

echo "PASS: ${TARBALL}"
