#!/usr/bin/env bash
# Puts an example of a rotation of who is on-call into <site>, as `oncall` publishes one, if it
# has none, as the bucket may not, or has one by which nobody is on-call today, as one which
# has not started is: one which started a few weeks ago, with an override next week, so that
# the page of it can be looked at, whatever the bucket has. And an example of what they have to
# do, as `oncall tasks` writes it, if there is none.
#
#   example.sh <site> <oncall>

set -euo pipefail

site="$1" oncall="$2"
given=$(mktemp -d)
trap 'rm -rf "$given"' EXIT
ago() { date -u -d "-$1" +%FT%TZ; }
if [[ ! -s "${site}/oncall/tasks.json" ]]; then
    cat > "${given}/pulls.json" <<JSON
[{"number": 1, "title": "An example of a pull request which nobody has", "user": {"login": "eve"}, "updated_at": "$(ago '5 hours')", "labels": [], "assignees": [], "head": {"sha": "e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1"}, "base": {"ref": "main"}},
 {"number": 2, "title": "An example of one which is stalled", "user": {"login": "fay"}, "updated_at": "$(ago '6 days')", "labels": [], "assignees": [{"login": "bob"}]},
 {"number": 3, "title": "An example of one which is waiting on its author", "user": {"login": "gus"}, "updated_at": "$(ago '9 days')", "labels": [{"name": "waiting"}], "assignees": []}]
JSON
    cat > "${given}/issues.json" <<JSON
[{"number": 4, "title": "An example of an issue to triage", "user": {"login": "hal"}, "created_at": "$(ago '2 days')"}]
JSON
    cat > "${given}/deploys.json" <<JSON
{"workflow_runs": [{"id": 5, "created_at": "$(ago '3 hours')", "head_sha": "e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1"}]}
JSON
    cat > "${given}/reviews.json" <<JSON
{"data": {"repository": {"pullRequests": {"pageInfo": {"hasNextPage": false}, "nodes": [
 {"number": 1, "reviewDecision": "REVIEW_REQUIRED", "comments": {"totalCount": 0}, "reviewThreads": {"totalCount": 0},
  "mergeable": "MERGEABLE", "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "PENDING"}}}]},
  "latestOpinionatedReviews": {"pageInfo": {"hasNextPage": false}, "nodes": []}},
 {"number": 2, "reviewDecision": "CHANGES_REQUESTED", "comments": {"totalCount": 4}, "reviewThreads": {"totalCount": 2},
  "mergeable": "CONFLICTING", "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "SUCCESS"}}}]},
  "latestOpinionatedReviews": {"pageInfo": {"hasNextPage": false}, "nodes": [{"state": "CHANGES_REQUESTED", "author": {"login": "bob"}}]}}]}}}}
JSON
    printf 'ann\nbob\n' > "${given}/maintainers"
    "$oncall" tasks --repo envoyproxy/envoy --out "${site}/oncall/tasks.json" \
        --pulls "${given}/pulls.json" --issues "${given}/issues.json" --deploys "${given}/deploys.json" \
        --reviews "${given}/reviews.json" --maintainers "${given}/maintainers" --waiting-label-prefix waiting
    echo "There is nothing of what is to be done, so an example of it is used."
fi
# Which is JSON, and so is YAML as well.
if [[ -s "${site}/oncall/rotation.json" ]] && "$oncall" who "${site}/oncall/rotation.json" > /dev/null 2>&1; then
    exit 0
fi
rm -f "${site}/oncall/rotation.json" "${site}/oncall/rotation.ics"
# The Sunday of this week, in UTC, as the rotation's weeks are from one.
sunday=$(date -u -d "-$(date -u +%w) days" +%F)
rotation="${given}/rotation.yaml"
cat > "$rotation" <<YAML
start_date: $(date -u -d "${sunday} -21 days" +%F)
updated: $(date -u +%F)
rotation: [ann, bob, cat, dan, eve]
overrides:
- start_date: $(date -u -d "${sunday} +9 days" +%F)
  duration_days: 3
  oncall: ann
  reason: An example of an override
YAML
"$oncall" publish "$rotation" "${site}/oncall" --source https://github.com/envoyproxy/envoy
echo "There is no rotation by which someone is on-call today, so an example of one is used:"
cat "${site}/oncall/rotation.json"
