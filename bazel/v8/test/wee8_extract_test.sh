#!/bin/bash
#
# Checks what `wee8_extract` keeps of a synthetic bundle, in which the content of
# each file is its path in the bundle.

set -euo pipefail

: "${LIB:?LIB must be set}"
: "${HEADERS:?HEADERS must be set}"
: "${WASM_C_API:?WASM_C_API must be set}"
: "${EXPECTED_LIB:?EXPECTED_LIB must be set}"
: "${EXPECTED_HEADERS:?EXPECTED_HEADERS must be set}"
: "${EXPECTED_WASM_C_API:?EXPECTED_WASM_C_API must be set}"

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

# assert_content <file> <path in the bundle>
assert_content() {
    local file="$1"
    local path="$2"
    if [[ "$(cat "$file")" != "$path" ]]; then
        fail "${file} is not ${path} of the bundle"
    fi
}

# assert_tree <dir> <prefix of the files in the bundle> <expected files, space separated>
assert_tree() {
    local dir="$1"
    local prefix="$2"
    local expected actual file
    expected="$(tr ' ' '\n' <<< "$3" | sort)"
    actual="$(cd "$dir" && find -L . -type f | sed 's|^\./||' | sort)"
    if [[ "$actual" != "$expected" ]]; then
        echo "expected:" >&2
        echo "$expected" >&2
        echo "actual:" >&2
        echo "$actual" >&2
        fail "unexpected files in ${dir}"
    fi
    for file in $3; do
        assert_content "${dir}/${file}" "${prefix}${file}"
    done
}

assert_content "$LIB" "$EXPECTED_LIB"
assert_tree "$HEADERS" "" "$EXPECTED_HEADERS"
assert_tree "$WASM_C_API" "third_party/" "$EXPECTED_WASM_C_API"

echo "PASS"
