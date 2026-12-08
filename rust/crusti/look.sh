#!/usr/bin/env bash
# Serves the site, as it is in the bucket, and looks at each of the pages listed, as a browser
# shows them, keeping a screenshot and the DOM of each. All of them are looked at before any
# that do not have what is expected fail it.
#
#   look.sh <site> <pages> <pages.yaml>
#
# <site> has the site at `ci/` and the reports beside it, as the bucket does.

set -uo pipefail

site="$1" pages="$2" list="$3"
port=8000
mkdir -p "$pages"
python3 -m http.server -d "$site" "$port" > /dev/null 2>&1 &
server=$!
trap 'kill "$server"' EXIT
for _ in $(seq 30); do
    curl -sSf -o /dev/null "http://localhost:${port}/ci/index.html" && break
    sleep 1
done

# The pages, as name, route and what is expected, a line each. Not as TSV, which would escape
# the backslashes of the regexes.
listed=$(yq -o=json '.' "$list" | jq -er 'to_entries[] | "\(.key)\t\(.value.route)\t\(.value.has)"') || {
    echo "::error::The pages to look at could not be read from ${list}"
    exit 1
}
if [[ -z "$listed" ]]; then
    echo "::error::There are no pages to look at in ${list}"
    exit 1
fi

browser=(google-chrome --headless=new --no-sandbox --disable-gpu "--window-size=1300,1600"
         --virtual-time-budget=15000)
failed=()
while IFS=$'\t' read -r name route expect; do
    url="http://localhost:${port}/ci/index.html#/${route}"
    "${browser[@]}" --screenshot="${pages}/${name}.png" "$url" 2> /dev/null
    "${browser[@]}" --dump-dom "$url" 2> /dev/null > "${pages}/${name}.html"
    if ! grep -q -- "$expect" "${pages}/${name}.html"; then
        echo "::error::${name} (${url}) does not have: ${expect}"
        failed+=("$name")
    fi
done <<< "$listed"

if (( ${#failed[@]} )); then
    echo "Not as expected: ${failed[*]}"
    exit 1
fi
