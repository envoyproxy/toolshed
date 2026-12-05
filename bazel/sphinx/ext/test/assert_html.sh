#!/bin/bash
# Checks a `sphinx_html` tarball of the docs in `root`, built with Sphinx itself: that the
# page is there, with the node of the config that it includes by path, and the link to the
# config that it is captioned with.
set -euo pipefail

: "${TAR:?TAR must be set}"
: "${TARBALL:?TARBALL must be set}"

fail() {
    echo "FAIL: $1" >&2
    exit 1
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

"$TAR" -xf "$TARBALL" -C "$tmp"
page="$tmp/index.html"
[[ -f "$page" ]] || fail "no index.html in the tarball"

grep -q 'id="route-config"' "$page" || fail "the include is not in the page"
grep -q 'route_config' "$page" || fail "the node is not in the page"
grep -q 'class="hll"' "$page" || fail "nothing is emphasized"
grep -q 'class="reference download internal"' "$page" || fail "there is no link to the config"
find "$tmp/_downloads" -name config.yaml | grep -q . || fail "the config is not in the downloads"
