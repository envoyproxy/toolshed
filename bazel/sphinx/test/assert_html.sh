#!/bin/bash
# Checks a `sphinx_html` tarball built with the fake `sphinx-build`: its compression (magic), its
# entries (the Sphinx source directory, as the fake copies it), their owner and mtime, and the
# arguments, build config and environment that `sphinx-build` was given.
set -euo pipefail

: "${TAR:?TAR must be set}"
: "${TARBALL:?TARBALL must be set}"
: "${MAGIC:?MAGIC must be set}"
: "${EXPECTED_ARGS:?EXPECTED_ARGS must be set}"
: "${EXPECTED_CONFIG:?EXPECTED_CONFIG must be set}"
: "${EXPECTED_LINK_SUFFIX?EXPECTED_LINK_SUFFIX must be set}"

fail() {
    echo "FAIL: $1" >&2
    exit 1
}

magic=$(od -An -t x1 -N 4 "$TARBALL" | tr -d ' \n')
[[ "$magic" == "${MAGIC}"* ]] || fail "unexpected magic ${magic} (expected ${MAGIC})"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Sorted, and with the layout of the Sphinx source directory: files at their paths, with the
# contents of the directory (tree artifact, in `generated` and at the root) and a file added to
# it, of the tarball (`archived`) and what the tool wrote (`made`).
"$TAR" -tf "$TARBALL" >"$tmp/list"
cat "$tmp/list"
diff -u - "$tmp/list" <<'EXPECTED' || fail "unexpected entries"
./
./_args.txt
./_build.json
./_link_suffix.txt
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

# Owned by root, with the fixed mtime.
"$TAR" -tvf "$TARBALL" >"$tmp/long"
if grep -Ev -- '^[-d][-rwx]{9} +[0-9]+ +root +root .* 2000 \./' "$tmp/long"; then
    fail "entries not owned by root, or without the fixed mtime"
fi

mkdir "$tmp/out"
"$TAR" -xf "$TARBALL" -C "$tmp/out"

# The doctrees are not part of the docs.
[[ ! -e "$tmp/out/.doctrees" ]] || fail "doctrees in the tarball"

grep -qx 'gen' "$tmp/out/generated/sub/gen.rst" || fail "generated/sub/gen.rst differs"
grep -qx 'More' "$tmp/out/api/more.rst" || fail "api/more.rst differs"

cat "$tmp/out/_build.json"
diff -u "$EXPECTED_CONFIG" "$tmp/out/_build.json" || fail "unexpected build config"

# The doctree directory is in the output tree, so its path depends on the configuration.
grep -v -- '\.work/doctrees$' "$tmp/out/_args.txt" >"$tmp/args"
cat "$tmp/args"
diff -u <(tr ' ' '\n' <<<"$EXPECTED_ARGS") "$tmp/args" || fail "unexpected sphinx-build arguments"
grep -q -- '\.work/doctrees$' "$tmp/out/_args.txt" || fail "no doctree directory"

link_suffix=$(cat "$tmp/out/_link_suffix.txt")
[[ "$link_suffix" == "$EXPECTED_LINK_SUFFIX" ]] \
    || fail "unexpected ENVOY_DOCS_LINK_SUFFIX: ${link_suffix} (expected ${EXPECTED_LINK_SUFFIX})"

echo "PASS: ${TARBALL}"
