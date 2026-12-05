#!/usr/bin/env bash

# Stands in for `sphinx-build` in the tests: copies the source directory to the output directory,
# along with the arguments and the build config it was given.

set -euo pipefail

ARGS=("$@")
OUT_DIR="${ARGS[$((${#ARGS[@]} - 1))]}"
SRC_DIR="${ARGS[$((${#ARGS[@]} - 2))]}"

mkdir -p "$OUT_DIR"
cp -R "${SRC_DIR}/." "${OUT_DIR}/"
# Everything but the source and output directories, which are absolute.
printf '%s\n' "${ARGS[@]:0:$((${#ARGS[@]} - 2))}" | sed "s|${PWD}/||" > "${OUT_DIR}/_args.txt"
sed "s|${PWD}/||" "$ENVOY_DOCS_BUILD_CONFIG" > "${OUT_DIR}/_build.json"
printf '%s\n' "${ENVOY_DOCS_LINK_SUFFIX-UNSET}" > "${OUT_DIR}/_link_suffix.txt"
