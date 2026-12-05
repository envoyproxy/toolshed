#!/usr/bin/env bash

# Generates Sphinx sources for the tests: a copy of the file that is its first argument, in the
# directory that is its last.

set -euo pipefail

cp "$1" "$2/made.rst"
