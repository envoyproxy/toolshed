#!/usr/bin/env bash
# Writes the preview's `branches.json` and `patches.json` from example-branches.json: makes a
# small repository that has those branches, with a commit for each one listed, and gives the
# commits' shas to `security branches` in place of the made-up ones, with the advisories that each
# names, so that the two files agree.
#
#   example-patches.sh <security> <directory>

set -euo pipefail

security="$(realpath "$1")" out="$(realpath "$2")"
here="$(cd "$(dirname "$0")" && pwd)"
made=$(mktemp -d)
trap 'rm -rf "$made"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=Someone GIT_AUTHOR_EMAIL=someone@example.com GIT_AUTHOR_DATE=2099-01-01T00:00:00Z
export GIT_COMMITTER_NAME=Someone GIT_COMMITTER_EMAIL=someone@example.com GIT_COMMITTER_DATE=2099-01-01T00:00:00Z
repo() { git -C "${made}/repo" "$@"; }
commit() {
    printf '%s\n' "$2" >> "${made}/repo/$1"
    repo add "$1"
    # One has a file that is not text too, which its row says.
    if [[ "$3" == "An example of a later fix" ]]; then
        printf 'a\0b' > "${made}/repo/example.bin"
        repo add example.bin
    fi
    repo commit -q -m "$3" ${4:+-m "$4"}
}
# What a commit says under its title: the advisory it fixes, and a description. One is a
# second patch for the same advisory, one has no description, one names no advisory, and one names
# an advisory that is in no release.
said() {
    case "$1" in
        "An example of a fix"|"An example of a fix (#101)"|"An example of a fix, adapted") printf 'An example of a description.\n\nFixes GHSA-3333-3333-3333' ;;
        "An example of another fix") echo "Fixes GHSA-2222-2222-2222" ;;
        "An example of a later fix") printf 'An example of a description.\n\nFixes GHSA-7777-7777-7777' ;;
        "An example of a withdrawn fix") printf 'An example of a description.\n\nFixes GHSA-6666-6666-6666' ;;
        "An example of a follow-up to a fix") printf 'Follow-up to #130, which removed the old reader.\n\nFixes GHSA-6666-6666-6666' ;;
        "An example of a patch of no release") printf 'An example of a description.\n\nFixes GHSA-5555-5555-5555' ;;
        *) echo "An example of a description." ;;
    esac
}

git init -q -b main "${made}/repo"
commit widget.txt "A widget." "Add the widget"
# Where the branches are, and what is public, as remotes of the clone. Nothing is fetched from them.
repo remote add origin https://forge.example/acme/widget-fixes
repo remote add public https://forge.example/acme/widget
repo update-ref refs/remotes/public/main main
commits="{}"
while IFS=$'\t' read -r base head; do
    repo checkout -q -B "$base" main
    commit LOCAL "$base" "Keep a file here"
    repo checkout -q -B "$head"
    while IFS=$'\t' read -r sha subject; do
        commit fixes.txt "$subject" "$subject" "$(said "$subject")"
        commits=$(jq -c --arg made_up "$sha" --arg sha "$(repo rev-parse HEAD)" --arg said "$(said "$subject")" \
            '.[$made_up] = {$sha, ids: [$said | match("GHSA(-[0-9a-z]{4}){3}"; "g").string]}' <<< "$commits")
    done < <(jq -r --arg head "$head" '.compares[] | select(.head == $head) | .commits[] | [.sha, .subject] | @tsv' "${here}/example-branches.json")
done < <(jq -r '.compares[] | [.base, .head] | @tsv' "${here}/example-branches.json")
jq --argjson commits "$commits" '.compares[].commits[] |= . + $commits[.sha] | .checks[].sha |= $commits[.].sha' \
    "${here}/example-branches.json" > "${made}/branches.json"
"$security" branches --config "${here}/example-releases.yaml" --unpublished < "${made}/branches.json" > "${out}/branches.json"
"$security" patches --config "${here}/example-releases.yaml" --clone "${made}/repo" --public public --unpublished > "${out}/patches.json"
