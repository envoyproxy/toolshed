#!/usr/bin/env bash
# Throwaway sample for measuring Copilot code review cost. Delete after test.
set -e

process() {
  local dir=$1
  for f in $(ls $dir); do          # unquoted, word-splits on spaces
    cp $dir/$f /backup/$f           # no quoting, no error check
  done
  echo "done"
}

process $1
