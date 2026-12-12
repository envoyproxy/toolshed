#!/usr/bin/env bash
# Puts what is in the bucket beside the site into <site>, as it is there: the reports of months,
# the test results of months, the badges of branches, when the reports were last checked, if the bucket says, and who is
# on-call, if there is a rotation, and what they have to do.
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
mkdir -p "${site}/oncall"
for name in oncall/rotation.json oncall/rotation.ics oncall/tasks.json stats/checked.json; do
    curl -sSf --retry 3 -o "${site}/${name}" "https://storage.googleapis.com/${bucket}/${name}" \
        || { rm -f "${site}/${name}"; echo "There is no ${name} in ${bucket}"; }
done
ls -l "${site}/ci" "${site}/stats/month" "${site}/junit/months"
