#!/usr/bin/env bash
# Puts an example of a rotation of who is on-call into <site>, as `oncall` publishes one, if it
# has none, as the bucket may not, or has one by which nobody is on-call today, as one which
# has not started is: one which started a few weeks ago, with an override next week, so that
# the page of it can be looked at, whatever the bucket has.
#
#   example.sh <site> <oncall>

set -euo pipefail

site="$1" oncall="$2"
# Which is JSON, and so is YAML as well.
if [[ -s "${site}/oncall/rotation.json" ]] && "$oncall" who "${site}/oncall/rotation.json" > /dev/null 2>&1; then
    exit 0
fi
rm -f "${site}/oncall/rotation.json" "${site}/oncall/rotation.ics"
# The Sunday of this week, in UTC, as the rotation's weeks are from one.
sunday=$(date -u -d "-$(date -u +%w) days" +%F)
rotation=$(mktemp --suffix=.yaml)
trap 'rm -f "$rotation"' EXIT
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
