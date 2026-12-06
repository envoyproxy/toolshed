#!/usr/bin/env bash
# Puts what is in the bucket beside the site into <site>, as it is there: the reports of months,
# the test results of months, and the badges of branches.
#
#   reports.sh <bucket> <site>

set -euo pipefail

bucket="$1" site="$2"
for prefix in stats/month/ junit/months/ stats/badge/; do
    names=$(curl -sSf --retry 3 \
                "https://storage.googleapis.com/storage/v1/b/${bucket}/o?prefix=${prefix}&fields=items(name),nextPageToken" \
            | jq -er 'if .nextPageToken then error("more than a page of \(.items | length)") else [.items[]?.name] end | .[]')
    mkdir -p "${site}/${prefix}"
    while read -r name; do
        mkdir -p "$(dirname "${site}/${name}")"
        curl -sSf --retry 3 -o "${site}/${name}" "https://storage.googleapis.com/${bucket}/${name}"
    done <<< "$names"
done
ls -l "${site}/ci" "${site}/stats/month" "${site}/junit/months"
