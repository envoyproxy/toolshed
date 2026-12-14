#!/usr/bin/env bash
# Serves the site, as it is in the bucket, and looks at each of the pages listed, as a browser
# shows them, keeping a screenshot and the DOM of each. All of them are looked at before any
# that do not have what is expected fail it. The empty comments Leptos marks places with
# (`<!---->`) are taken out of a page before it is checked, and are kept in the DOM saved.
#
#   look.sh <site> <pages> <pages.yaml>
#
# <site> has the site at `ci/` and the reports beside it, as the bucket does.

set -uo pipefail

site="$1" pages="$2" list="$3"
port=8000
mkdir -p "$pages"
python3 -m http.server --bind 127.0.0.1 -d "$site" "$port" > /dev/null 2>&1 &
server=$!
profiles=$(mktemp -d)
trap 'kill "$server"; rm -rf "$profiles"' EXIT
for _ in $(seq 30); do
    curl -sSf -o /dev/null "http://127.0.0.1:${port}/ci/index.html" && break
    sleep 1
done

# The pages, as name, route and what is expected, a line each. Not as TSV, which would escape
# the backslashes of the regexes.
listed=$(yq -o=json '.' "$list" | jq -er 'to_entries[] | if (.value.route | type) == "string" and (.value.has | type) == "string" and .value.has != "" then "\(.key)\u001f\(.value.route)\u001f\(.value.has)" else error("\(.key) needs a route and a has") end') || {
    echo "::error::The pages to look at could not be read from ${list}"
    exit 1
}
if [[ -z "$listed" ]]; then
    echo "::error::There are no pages to look at in ${list}"
    exit 1
fi

browser=(google-chrome --headless=new --no-sandbox --disable-gpu "--window-size=1300,1600"
         --virtual-time-budget=15000)
# Each look has a profile of its own, so that nothing kept by one page is seen by the next. Chrome
# leaves behind those it makes itself, and temporary files.
look() {
    TMPDIR="$profiles" "${browser[@]}" --user-data-dir="$(mktemp -d -p "$profiles")" "$@" 2> /dev/null
}
failed=()
while IFS=$'\x1f' read -r name route expect; do
    url="http://127.0.0.1:${port}/ci/index.html#/${route}"
    look --screenshot="${pages}/${name}.png" "$url"
    look --dump-dom "$url" > "${pages}/${name}.html"
    # Leptos marks places in the page with empty comments. Where it puts them depends on how
    # the site was built, so they are taken out before the page is checked.
    if ! grep -q -- "$expect" <(sed 's/<!---->//g' "${pages}/${name}.html"); then
        echo "::error::${name} (${url}) does not have: ${expect}"
        failed+=("$name")
    fi
done <<< "$listed"

if (( ${#failed[@]} )); then
    echo "Not as expected: ${failed[*]}"
    exit 1
fi
