# Pass rates of CI from the checks on a branch's commits, and reports of them.
#
# Nothing here talks to GitHub. What is wanted from it is asked for as requests,
# which something else makes, and what it returned is given back:
#
#   period, date and the time -> frame      the period to report on
#   branch patterns -> ref_requests -> branches
#   frame and branches -> commit_requests -> raw
#   fetched commits and checks -> runs, job_requests -> fetched_jobs
#   fetched commits, checks and jobs -> report
#   reports of the months of a year -> year
#   report -> summary (GFM), slack (a `chat.postMessage` payload)
#
# A request is `{id, path, params, paged}` for the REST API, `paged` being the
# key of the list in a page, or `{id, query, variables, connection}` for
# GraphQL, `connection` being the path to what the query's `$cursor` pages
# through. What comes back is an object of what was returned for each, by `id`:
# the response, the items of every page, or the nodes of the connection.
#
# The fetched data, a "raw" report, is the frame of the report and what GitHub
# returned, unprocessed:
#
#   {schema, repo, period, frame, complete, generated, since, until,
#    branches: {<branch>: [{sha, date, title,
#                           checks: [{name, status, conclusion, run_id, title, text}]}]},
#    jobs: {<run id>: [{name, conclusion}]}}
#
# `status` and `conclusion` are as the GraphQL API gives them for a check run
# (`COMPLETED`, `SUCCESS`), and a job's `conclusion` as the REST API does
# (`failure`). `period` is `day`, `week`, `month` or `year`, and the times are
# `%Y-%m-%dT%H:%M:%SZ`.

def SCHEMA: 7;

def OUTCOMES: ["success", "failure", "cancelled", "pending", "other"];

# The finishing job fails whenever anything else did.
def FINISH_JOB: "request / complete";

# The check names the calling job (`build-openssl`), and the run has that job's
# own jobs (`Check / OpenSSL (test) / ...`), so they are matched on what is
# left without these.
def GENERIC_WORDS: ["build", "check", "checks", "test", "tests"];

def TOP_JOBS: 20;
def CHART_JOBS: 15;
def TREND_JOBS: 10;

def CELLS: {success: "🟩", failure: "🟥", cancelled: "⬛", pending: "🟨", other: "🟨"};
def NO_CHECK: "⬜";

# Lowest pass rate for each colour: full green, darker green, orange, then red.
def RATE_COLOURS: [[100, "#2da44e"], [90, "#116329"], [80, "#bc4c00"], [0, "#cf222e"]];

# The same scale as cells, which have no darker green.
def RATE_CELLS: [[100, "🟩"], [90, "🟨"], [80, "🟧"], [0, "🟥"]];

def COMMITS_ROW: "Commits green";

# Mermaid's default plot colour is too pale to see as a line.
def GREEN: "#2da44e";
def RED: "#cf222e";


# Checks

# What requested a check, from its text: `Envoy/Checks (pr/49230/release/v1.37@08dc2dd)`
# or `Envoy/Checks (postsubmit/main@1e013e6)`, or, of one which has not started,
# the request it waits on: `Request ([postsubmit/main@1e013e6](...))`. One with
# no text has none.
def context:
  [(.text // "") | match("\\(\\[?(postsubmit|pr)/([^)\\]\\s]*)@[0-9a-f]+[)\\]]")]
  | first
  | if . then {kind: .captures[0].string, ref: .captures[1].string} else null end;

# Jobs which are allowed to fail do not fail their check, which says so in its
# text instead: `Allowed-to-fail checks failed: build-openssl`
def allowed:
  [(.text // "") | match("Allowed-to-fail checks failed: *([\\w ,-]+)")]
  | first
  | if . then [.captures[0].string | scan("[\\w-]+")] else [] end;

# A check which timed out failed. One whose workflow could not start is `other`, as that is
# GitHub's doing rather than the CI's, and it is to be run again.
def FAILED: ["failure", "timed_out"];

# A check which was finished as cancelled before it ran, as what its workflow
# waits on, such as another workflow, did not pass, so ran nothing of its own:
# the cause is said elsewhere. Its title says it is `completed`, where one
# which ran says how it concluded.
def knocked_on:
  .conclusion == "CANCELLED" and ((.title // "") | endswith(" (completed)"));

def outcome:
  if .status != "COMPLETED" then
    "pending"
  elif knocked_on then
    "skipped"
  else
    ((.conclusion // "") | ascii_downcase) as $conclusion
    | if (FAILED | index($conclusion)) then "failure"
      elif (OUTCOMES + ["skipped"] | index($conclusion)) then $conclusion
      else "other" end
  end;

def is_digits: test("^[0-9]+$");

# A fetched commit as its checks for the branch, or nothing if it is not the
# branch's.
#
# A stack which is merged without being rewritten keeps its commit ids, so the
# head commit also carries the checks of its pull request, and a new release
# branch starts with the commits, and checks, of the branch it was cut from.
def commit($branch):
  ([.checks[]
    | . as $check
    | context as $context
    | select($context)
    | [$check, $context]]) as $known
  | ([$known[]
      | select(.[1] == {kind: "postsubmit", ref: $branch})
      | .[0]
      | outcome as $outcome
      # Skipped means nothing was run for this commit.
      | select($outcome != "skipped")
      | {workflow: .name,
         outcome: $outcome,
         run_id: ((.run_id // "") | tostring),
         allowed: allowed,
         queued: (.status == "QUEUED")}
        # When one still queued was queued, which GitHub gives as when it started.
        + (if .status == "QUEUED" and .startedAt then {queued_at: .startedAt} else {} end)]
      # One still queued of a workflow which was requested again, and started,
      # is of a request which never did, which is left out, as what came of the
      # workflow is said by the rest.
      | ([.[] | select(.queued | not) | .workflow] | unique) as $started
      | map(select((.queued | not) or ((.workflow as $workflow | $started | index($workflow)) | not)))) as $checks
  | (any($known[]; .[1].kind == "postsubmit" and .[1].ref != $branch)) as $elsewhere
  | if $elsewhere and ($checks | length) == 0 then
      # Pushed to another branch, before this one was cut from it.
      empty
    else
      {sha, date, title, checks: $checks}
    end;

def commits($branch): [.[] | commit($branch)];

# The runs whose jobs are wanted: with `$all` every run for the branches, and
# otherwise those which failed, or had a job which was allowed to.
def runs($all):
  [.branches
   | to_entries[]
   | .key as $branch
   | .value
   | commits($branch)[]
   | .checks[]
   | select(($all or .outcome == "failure" or (.allowed | length) > 0) and (.run_id | is_digits))
   | .run_id]
  | unique;

def runs: runs(false);

# `Check (postsubmit/main@1e013e6) / asan / ...` -> `Check / asan / ...`
def job_name: gsub("\\s*\\((?:postsubmit|pr)/[^)]*\\)"; "");

# Add the names of the run's failed jobs to a check, apart from those which
# were allowed to fail; or, if none failed, as when the run timed out, those
# which were cancelled, as they did not pass either.
def with_jobs($jobs):
  if $jobs == null then
    .
  else
    ([$jobs[] | select(.conclusion as $conclusion | FAILED | index($conclusion)) | .name | job_name] | sort) as $failed
    | ([$jobs[] | select(.conclusion == "cancelled") | .name | job_name] - [FINISH_JOB] | sort) as $cancelled
    | ([.allowed[]
        | ascii_downcase
        | split("[-_]"; null)[]
        | select(. != "" and (. as $word | GENERIC_WORDS | index($word) | not))]
       | unique) as $words
    | def allowed_of: [.[] | select(ascii_downcase as $job | any($words[]; . as $word | $job | contains($word)))];
    ($failed | allowed_of) as $allowed
    | .allowed_jobs = $allowed
    | if .outcome == "failure" then
        ($failed - $allowed) as $required
        | ($cancelled - ($cancelled | allowed_of)) as $cancelled
        | .failed_jobs = (($required - [FINISH_JOB])
                          | if length > 0 then .
                            elif ($cancelled | length) > 0 then $cancelled
                            else $required end)
      else . end
  end;


# Rates

def counter: OUTCOMES | map({key: ., value: 0}) | from_entries;

def round2: . * 100 | round | . / 100;

# Cancelled is not a pass.
def rate:
  (.success + .failure + .cancelled) as $total
  | if $total > 0 then (100 * .success / $total | round2) else null end;

def commits_rate($with_ci; $not_green):
  if $with_ci > 0 then (100 * ($with_ci - $not_green) / $with_ci | round2) else null end;

def with_rate: . + {pass_rate: rate};

def sum(counters):
  reduce counters as $counts (
    counter;
    reduce OUTCOMES[] as $outcome (.; .[$outcome] += ($counts[$outcome] // 0)))
  | with_rate;

# Entries which have the same name, added up and with the most first.
def most_common:
  reduce .[] as $name ({}; .[$name] += 1)
  | to_entries
  | sort_by(-.value)
  | from_entries;

def by_name(f): group_by(f) | map({key: (.[0] | f), value: .}) | from_entries;

# The order of the checks of a commit, the oldest first, by their runs, and
# those which have none, as they never started, first.
def run_order:
  if (.run_id | is_digits) then (.run_id | tonumber) else 0 end;

# Outcomes per workflow, a list as a commit can be requested more than once.
def by_workflow:
  sort_by(run_order)
  | reduce .[] as $check ({}; .[$check.workflow] += [$check.outcome]);

# The ids of the runs of each workflow, in the order of their outcomes in `by_workflow`, and
# `""` for a run whose id is not known.
def runs_by_workflow:
  sort_by(run_order)
  | reduce .[] as $check ({}; .[$check.workflow] += [$check.run_id]);

# The workflows which have not started: still queued, which a run which is
# going, as one run again is, is not. A commit has a check still queued only of
# a workflow none of whose checks started, as `commit` leaves out the rest.
def queued_by_workflow:
  [.[] | select(.queued // false) | .workflow] | unique;

# When each workflow still queued was last queued, as it may be requested
# again, if that is known.
def queued_since:
  reduce (.[] | select((.queued // false) and .queued_at)) as $check
    ({}; .[$check.workflow] |= ([., $check.queued_at] | max));

def not_green: any(.checks[]; .outcome == "failure" or .outcome == "cancelled");

# Whether CI ran for a commit: any of its checks started.
def ran: any(.checks[]; .queued | not);

def counts(checks; f):
  [checks]
  | by_name(f)
  | map_values(sum(.[] | {(.outcome): 1}));

def jobs_of(checks):
  [checks]
  | by_name(.workflow)
  | map_values(map(.jobs[]) | most_common);

# A branch's commits, with their checks, as its pass rates.
def aggregate:
  . as $commits
  | ([$commits[] | select(ran)] | length) as $with_ci
  | ([$commits[] | select(not_green)] | length) as $not_green
  | ([$commits[]
      | . as $commit
      | .checks[]
      | select(.allowed | length > 0)
      | {sha: $commit.sha,
         date: $commit.date,
         workflow,
         run_id,
         # Not a failure of the check, so not in any rate, but worth seeing.
         jobs: (if ((.allowed_jobs // []) | length) > 0 then
                  .allowed_jobs
                else
                  .allowed
                end)}]) as $allowed
  | ([$commits[]
      | . as $commit
      | .checks[]
      | select(.outcome == "failure")
      | {sha: $commit.sha,
         date: $commit.date,
         workflow,
         run_id,
         jobs: (.failed_jobs // [])}]) as $failures
  | {commits: ($commits | length),
     commits_with_ci: $with_ci,
     commits_not_green: $not_green,
     commits_pass_rate: commits_rate($with_ci; $not_green),
     total: sum($commits[].checks[] | {(.outcome): 1}),
     groups: counts($commits[].checks[]; .workflow | split("/")[0]),
     workflows: counts($commits[].checks[]; .workflow),
     failed_jobs: jobs_of($failures[]),
     allowed_failed_jobs: jobs_of($allowed[]),
     history: ($commits
               | sort_by(.date)
               | map({sha, date, title, checks: (.checks | by_workflow), runs: (.checks | runs_by_workflow)}
                     + ((.checks | queued_by_workflow) as $queued
                        | if ($queued | length) > 0 then {queued: $queued} else {} end)
                     + ((.checks | queued_since) as $since
                        | if ($since | length) > 0 then {queued_since: $since} else {} end))),
     days: ($commits
            | by_name(.date[:10])
            | map_values(
                ([.[] | select(ran)] | length) as $day_with_ci
                | ([.[] | select(not_green)] | length) as $day_not_green
                | {commits: length,
                   commits_with_ci: $day_with_ci,
                   commits_not_green: $day_not_green,
                   commits_pass_rate: commits_rate($day_with_ci; $day_not_green),
                   workflows: counts(.[].checks[]; .workflow)})),
     failures: $failures,
     allowed_failures: $allowed};

# Fetched commits, checks and jobs as a report.
def report($jobs):
  . as $raw
  | del(.branches, .jobs)
  | .schema = SCHEMA
  | .branches = (
      $raw.branches
      | to_entries
      | map(.key as $branch
            | .value |= (commits($branch) | map(.checks |= map(with_jobs($jobs[.run_id]))))
            # A release branch has the history of `main` from before it was cut,
            # so having commits in the period does not mean it existed.
            | select($branch == "main" or any(.value[]; ran))
            | .value |= aggregate)
      | from_entries);

def report: report(.jobs // {});


# Years

def version_key: [scan("\\d+") | tonumber];

# One branch's data for a year, from its data for each month.
def merge:
  . as $parts
  | def summed(f):
      ([$parts[] | f | keys_unsorted[]] | unique) as $names
      | [$names[] as $name | {key: $name, value: sum($parts[] | f | .[$name] // {})}]
      | from_entries;
    def counted(f):
      [$parts[] | f | to_entries[]]
      | by_name(.key)
      | map_values(
          reduce (.[].value | to_entries[]) as $job ({}; .[$job.key] += $job.value)
          | to_entries
          | sort_by(-.value)
          | from_entries);
    ([$parts[].commits_with_ci] | add) as $with_ci
    | ([$parts[].commits_not_green] | add) as $not_green
    | {commits: ([$parts[].commits] | add),
       commits_with_ci: $with_ci,
       commits_not_green: $not_green,
       commits_pass_rate: commits_rate($with_ci; $not_green),
       total: sum($parts[].total),
       groups: summed(.groups),
       workflows: summed(.workflows),
       failed_jobs: counted(.failed_jobs),
       allowed_failed_jobs: counted(.allowed_failed_jobs),
       # Per commit, which a year has too many of to show.
       history: [],
       days: ([$parts[].days | to_entries | sort_by(.key)[]] | from_entries),
       failures: [$parts[].failures[]],
       allowed_failures: [$parts[].allowed_failures[]]};

# The reports of months as the report of a year. GitHub keeps neither checks
# nor workflow runs for that long, so a year cannot be fetched.
#
# The input is the monthly reports, and `$frame` is `{repo, frame, generated}`
# with `frame` the year: reports of other years, periods and repositories are
# ignored. It is an error if the year's monthly reports are all for other
# repositories, as that is most likely the wrong `repo`.
def year($frame):
  . as $reports
  | ($frame.frame | tostring) as $year
  | "\($year)-01-01T00:00:00Z" as $since
  | "\(($year | tonumber) + 1)-01-01T00:00:00Z" as $until
  | ($frame.generated >= $until) as $complete
  | [$reports[] | select(.period == "month" and (.frame | startswith("\($year)-")))] as $found
  | [$found[] | select(.repo == $frame.repo)] as $months
  | if ($months | length) == 0 and ($found | length) > 0 then
      # Easily done when running from a fork or a staging repository.
      error(
        "The monthly reports for \($year) are for "
        + ([$found[].repo] | unique | join(", "))
        + ", not \($frame.repo)")
    elif any($months[]; .schema != SCHEMA) then
      error(
        "The report for "
        + ([$months[] | select(.schema != SCHEMA) | .frame] | join(", "))
        + " does not have schema \(SCHEMA): it needs regenerating")
    else
      # The last one wins should a month be there twice.
      ($months | by_name(.frame) | map_values(last)) as $by_month
      | ([range(1; 13) | "\($year)-\(if . < 10 then "0" else "" end)\(.)"]
         | if $complete then . else map(select(. <= $frame.generated[:7])) end) as $expected
      | ([$by_month[].branches | keys_unsorted[]]
         | unique
         | sort_by([. != "main", (version_key | map(-.))])) as $branches
      | {schema: SCHEMA,
         repo: $frame.repo,
         period: "year",
         frame: $year,
         complete: $complete,
         generated: $frame.generated,
         since: $since,
         until: $until,
         branches: ([$branches[] as $branch
                     | {key: $branch,
                        value: ([$by_month[].branches[$branch] | select(.)] | merge)}]
                    | from_entries),
         months: ($by_month | keys),
         missing: ($expected - ($by_month | keys))}
    end;


# Dates

def day_time: strptime("%Y-%m-%d") | mktime;

def to_day: strftime("%Y-%m-%d");

# The Sunday which starts the week a day is in.
def week_of: day_time | . - (gmtime[6] * 86400) | to_day;

# The days of the period so far.
def days:
  .since[:10] as $since
  | (if .complete then
       .until[:10]
     else
       # To date: the days which have not happened yet are not part of it.
       [.until[:10], (.generated[:10] | day_time + 86400 | to_day)] | min
     end) as $stop
  | [$since
     | day_time
     | recurse(. + 86400; (. | to_day) < $stop)
     | to_day
     | select(. < $stop)];

def grouped(f):
  reduce .[] as $day ([]; ($day | f) as $key
                         | if length > 0 and last.key == $key then
                             last.value += [$day]
                           else
                             . + [{key: $key, value: [$day]}]
                           end);

def month_label: day_time | strftime("%b");

def week_label: day_time | strftime("%b") + " " + (gmtime[2] | tostring);

# The days of the period so far, as weeks from Sunday.
def weeks:
  .since[:10] as $since
  | days
  | grouped([week_of, $since] | max)
  | map(.key |= week_label);

# The days of the period so far, as months.
def months: days | grouped(month_label);

# The days of the period so far as months, each as its weeks from Sunday. A
# week which crosses into the next month is split between them.
def months_of_weeks: months | map(.value |= (grouped(week_of) | map(.value)));


# Frames

def stamp: strftime("%Y-%m-%dT%H:%M:%SZ");

def pad2: tostring | if length < 2 then "0" + . else . end;

# A day (`2026-11-22`), which has to be one there is.
def valid_day:
  . as $day
  | (try (day_time | to_day) catch null) as $parsed
  | if $parsed == $day then . else error("Not a date (YYYY-MM-DD): \($day)") end;

def month_of: .[:7] + "-01";

def next_month:
  (.[:4] | tonumber) as $year
  | (.[5:7] | tonumber) as $month
  | if $month == 12 then "\($year + 1)-01-01" else "\($year)-\($month + 1 | pad2)-01" end;

def last_month:
  (.[:4] | tonumber) as $year
  | (.[5:7] | tonumber) as $month
  | if $month == 1 then "\($year - 1)-12-01" else "\($year)-\($month - 1 | pad2)-01" end;

# The period (`day`, `week`, `month` or `year`) which has the day `$date` in
# it, or the last one to have ended when there is no `$date`. `$now` is the
# time, in seconds.
#
# Days run from midnight UTC, weeks from Sunday to Sunday and months from the
# 1st, so that reports can be compiled. A period which has not ended is not `complete`,
# and is reported to date.
def frame($period; $date; $now):
  ($now | to_day) as $today
  | (if ($date // "") == "" then null else ($date | valid_day) end) as $day
  | (if $period == "year" then
       (($day // $today)[:4] | tonumber | if $day then . else . - 1 end) as $year
       | {start: "\($year)-01-01", end: "\($year + 1)-01-01", frame: "\($year)"}
     elif $period == "month" then
       (if $day then $day | month_of else $today | month_of | last_month end) as $start
       | {start: $start, end: ($start | next_month), frame: $start[:7]}
     elif $period == "week" then
       (($day // ($today | day_time - 7 * 86400 | to_day)) | week_of) as $start
       | {start: $start, end: ($start | day_time + 7 * 86400 | to_day), frame: $start}
     elif $period == "day" then
       ($day // ($today | day_time - 86400 | to_day)) as $start
       | {start: $start, end: ($start | day_time + 86400 | to_day), frame: $start}
     else
       error("Not a period: \($period)")
     end) as $found
  | {period: $period,
     frame: $found.frame,
     complete: ($now >= ($found.end | day_time)),
     generated: ($now | floor | stamp),
     since: "\($found.start)T00:00:00Z",
     until: "\($found.end)T00:00:00Z"};

# `day-2026-11-22`, `week-2026-11-22`, `month-2026-11`, `year-2026`
def frame_name: "\(.period)-\(.frame)";


# Fetching

# The `ci-envoy` app, which posts the checks. Workflow tokens cannot look an
# app up by its slug.
def CI_APP_ID: 419860;

# Commits with their checks, a page at a time: far fewer requests than a call
# per commit, which matters as only the head commit of a push has any checks.
def COMMITS_QUERY:
  ["query($owner: String!, $name: String!, $ref: String!, $since: GitTimestamp!,",
   "      $until: GitTimestamp!, $app: Int!, $cursor: String) {",
   "  repository(owner: $owner, name: $name) {",
   "    ref(qualifiedName: $ref) {",
   "      target {",
   "        ... on Commit {",
   "          history(first: 50, since: $since, until: $until, after: $cursor) {",
   "            pageInfo { hasNextPage endCursor }",
   "            nodes {",
   "              oid",
   "              committedDate",
   "              messageHeadline",
   "              checkSuites(first: 20, filterBy: {appId: $app}) {",
   "                pageInfo { hasNextPage }",
   "                nodes {",
   "                  checkRuns(first: 100, filterBy: {checkType: ALL}) {",
   "                    pageInfo { hasNextPage }",
   "                    nodes { name status conclusion externalId title text startedAt }",
   "                  }",
   "                }",
   "              }",
   "            }",
   "          }",
   "        }",
   "      }",
   "    }",
   "  }",
   "}"]
  | join("\n");

# `main, release/v*` -> `["main", "release/v*"]`
def patterns: [splits(",") | gsub("^\\s+|\\s+$"; "") | select(. != "")];

def is_pattern: test("[*?\\[]");

# A shell pattern as a regex, matching as Python's `fnmatchcase` does: `*`
# matches `/` too, a class is negated with `!` and can start with a literal `]`,
# and a `[` which is never closed is itself.
#
# A class is made as `fnmatch.translate` makes one, step for step, as what a
# range is and what is left when one runs backwards are its own: the class is
# cut at each `-` which can be a range, the ranges with nothing in them are
# taken out, and only then is it seen whether what is left is negated.
def glob_regex:
  def class:
    (.[1:-1] | explode) as $chars
    | ($chars | length) as $length
    | def escaped: implode | gsub("(?<char>[\\\\\\[\\]^&~|-])"; "\\\(.char)");
      last(
        {chunks: [], from: 0, at: (if $chars[0] == 33 then 2 else 1 end)}
        | recurse(
            . as $state
            | (first(range($state.at; $length) | select($chars[.] == 45)) // null) as $hyphen
            | if $hyphen == null then
                empty
              else
                {chunks: ($state.chunks + [$chars[$state.from:$hyphen]]),
                 from: ($hyphen + 1),
                 at: ($hyphen + 3)}
              end))
    | (.chunks as $chunks
       | $chars[.from:] as $rest
       | if ($rest | length) > 0 then $chunks + [$rest]
         elif ($chunks | length) > 0 then $chunks[:-1] + [$chunks[-1] + [45]]
         else [[]] end) as $chunks
    | reduce range(($chunks | length) - 1; 0; -1) as $at (
        $chunks;
        if .[$at - 1][-1] > .[$at][0] then
          .[$at - 1] = .[$at - 1][:-1] + .[$at][1:] | del(.[$at])
        else . end)
    # A `!` is not escaped, so it is still the first of what is left if it was.
    | map(escaped)
    | join("-")
    | if . == "" then "(?!)"
      elif . == "!" then "."
      elif startswith("!") then "[^" + .[1:] + "]"
      else "[" + . + "]" end;
  [match(
      "\\*|\\?"
      + "|\\[!(?:\\][^\\]]*|[^\\]]+)\\]"
      + "|\\[(?!!)(?:\\][^\\]]*|[^\\]]+)\\]"
      + "|.";
      "g").string
   | if . == "*" then ".*"
     elif . == "?" then "."
     elif length > 1 then class
     elif test("[\\\\^$.|+(){}\\[\\]]") then "\\" + .
     else . end]
  | "^" + join("") + "$";

# A path, or part of one, as it goes in a URL: `release/v%31` -> `release/v%2531`
def uri_path: split("/") | map(@uri) | join("/");

# The branches which could match each pattern: names are not looked up.
def ref_requests($repo):
  [patterns[]
   | select(is_pattern)
   | {id: .,
      path: (
        "/repos/\($repo | uri_path)/git/matching-refs/heads/"
        + (sub("[*?\\[].*$"; "") | uri_path))}];

# Branch names and patterns as branches, those of a pattern newest version
# first. `$refs` is what was fetched for `ref_requests`.
def branches($refs):
  reduce (patterns[]
          | . as $pattern
          | if is_pattern then
              glob_regex as $regex
              | [($refs[$pattern] // [])[]
                 | .ref
                 | ltrimstr("refs/heads/")
                 | select(test($regex))]
              | sort_by(version_key)
              | reverse[]
            else . end) as $branch
    ([]; if any(.[]; . == $branch) then . else . + [$branch] end);

# The commits of each branch in the frame, which is the input, with their
# checks.
#
# A commit is in the period of its committer date, not its author date. Merging
# a pull request, squashed or rebased, sets that to when it was merged, so it is
# when the commit reached the branch. Only commits which are pushed directly
# keep an earlier date: they are tested when they are pushed but counted when
# they were committed.
def commit_requests($repo; $branches; $app):
  . as $frame
  | ($repo | split("/")) as [$owner, $name]
  | [$branches[]
     | {id: .,
        query: COMMITS_QUERY,
        variables: {
          owner: $owner,
          name: $name,
          ref: "refs/heads/\(.)",
          since: $frame.since,
          # `until` is inclusive in the API, and the next period starts on it.
          until: ($frame.until | fromdate - 1 | todate),
          app: $app},
        connection: ["repository", "ref", "target", "history"]}];

def fetched_commit:
  if (.checkSuites.pageInfo.hasNextPage
      or any(.checkSuites.nodes[]; .checkRuns.pageInfo.hasNextPage)) then
    # A request makes a check per workflow, so this is a commit which was
    # requested many times over. Better to stop than to report on some of its
    # checks.
    error("Commit \(.oid) has more checks than are fetched")
  else
    {sha: .oid,
     date: .committedDate,
     title: .messageHeadline,
     checks: [.checkSuites.nodes[].checkRuns.nodes[]
              | {name, status, conclusion, run_id: .externalId, title, text, startedAt}]}
  end;

# The frame, which is the input, and what was fetched for `commit_requests`,
# as a raw report. Branches with no commits in the period are left out.
def raw($repo; $branches; $commits):
  {schema: SCHEMA, repo: $repo}
  + .
  + {branches: (
      [$branches[]
       | {key: ., value: [($commits[.] // [])[] | fetched_commit]}
       | select(.value | length > 0)]
      | from_entries)};

# The jobs of the runs which are wanted, for a raw report.
def job_requests($all):
  .repo as $repo
  | [runs($all)[]
     | {id: .,
        path: "/repos/\($repo | uri_path)/actions/runs/\(.)/jobs",
        params: {filter: "latest"},
        paged: "jobs"}];

def job_requests: job_requests(false);

# What was fetched for `job_requests` as the jobs of a raw report.
def fetched_jobs: map_values(map({name, conclusion}));


# Summary

def pad1: if test("\\.") then . else . + ".0" end;

def fixed1: . * 10 | round | . / 10 | tostring | pad1;

def pct: if . == null then "-" else "\(fixed1)%" end;

def at_least($scale): . as $rate | first($scale[] | select($rate >= .[0]) | .[1]);

# The rate as coloured text, which in GitHub Markdown takes inline math.
def coloured:
  if . == null then
    ""
  else
    " $`\\color{\(at_least(RATE_COLOURS))}{\\textsf{\(fixed1)\\%}}`$ of commits green"
  end;

def rate_cell: if . == null then NO_CHECK else at_least(RATE_CELLS) end;

def row($name):
  "| \($name) | \(.success) | \(.failure) | \(.cancelled) | \(.pass_rate | pct) |";

# Workflows which were not all green, and the rest.
def noisy: [.workflows | to_entries[] | select(.value.failure > 0 or .value.cancelled > 0) | .key];

def quiet: noisy as $noisy | (.workflows | keys_unsorted) - $noisy;

# `$rows` are `[name, [cell, ...]]`.
def table($first; $heads; $rows):
  ["| \($first) | \($heads | join(" | ")) |",
   "|---|" + ("---|" * ($heads | length)),
   ($rows[] | "| \(.[0]) | \(.[1] | join(" | ")) |"),
   ""];

# A cell per tested commit, in push order, for each workflow which was not all
# green.
def strip:
  noisy as $noisy
  # Only the head commit of a push is tested.
  | ([.history[] | select(((.queued // []) | length) < (.checks | length))]
     | map(. + {day: .date[:10]})
     | grouped(.day)) as $days
  | if ($days | length) == 0 or ($noisy | length) == 0 then
      []
    else
      table(
        "Workflow";
        [$days[].key | day_time | strftime("%a") + " " + strftime("%d")];
        [$noisy[] as $name
         | [$name,
            [$days[].value
             | map(.checks[$name]
                   | if . then map(CELLS[.]) | join("") else NO_CHECK end)
             | join("")]]])
      + ["One cell per commit, oldest first: \(CELLS.success) passed, "
         + "\(CELLS.failure) failed, \(CELLS.cancelled) cancelled, "
         + "\(CELLS.pending) not finished, \(NO_CHECK) not run. "
         + "Commits with no CI are left out.",
         ""]
    end;

# Pass rate over some days, of commits or (with a name) of a workflow.
def over($days; $name):
  [.days[$days[]] | select(.)] as $found
  | if $name == null then
      commits_rate([$found[].commits_with_ci] | add // 0; [$found[].commits_not_green] | add // 0)
    else
      sum($found[].workflows[$name] | select(.)) | .pass_rate
    end;

# A cell per day or week, coloured by pass rate, for each workflow not all
# green. `$groups` are the columns as `{key, value}`, each value a list of
# cells, each the days the cell covers.
def grid($groups; $first; $cell):
  . as $data
  | table(
      $first;
      [$groups[].key];
      [(null, noisy[]) as $name
       | [($name // COMMITS_ROW),
          [$groups[].value | map(. as $days | $data | over($days; $name) | rate_cell) | join("")]]])
  + ["One cell per \($cell), by pass rate: "
     + ([RATE_CELLS[]
         | "\(.[1]) "
           + (if .[0] == 100 then "100%" elif .[0] > 0 then "\(.[0])% or more" else "less" end)]
        | join(", "))
     + ", \(NO_CHECK) nothing run.",
     ""];

def chart($colour; $lines):
  ["```mermaid",
   "%%{init: {\"themeVariables\": {\"xyChart\": {\"plotColorPalette\": \"\($colour)\"}}}}%%",
   $lines[],
   "```",
   ""];

# Pass rates per week or month: a table with each noisy workflow, and a chart
# of commits. `$buckets` are `{key, value}` with the days of each.
def trend($buckets; $unit):
  . as $data
  | table(
      "Per \($unit)";
      [$buckets[].key];
      [(null, noisy[]) as $name
       | [($name // COMMITS_ROW),
          [$buckets[].value as $days | $data | over($days; $name) | pct]]])
  + ([$buckets[]
      | .value as $days
      | {key, value: ($data | over($days; null))}
      | select(.value != null)]
     # A flat line at 100% says nothing, and is hard to see.
     | if length > 1 and ([.[].value] | min) < 100 then
         chart(
           GREEN;
           ["xychart-beta",
            "    title \"Commits green per \($unit)\"",
            "    x-axis [\(map("\"\(.key)\"") | join(", "))]",
            "    y-axis \"%\" 0 --> 100",
            "    line [\(map(.value | tostring) | join(", "))]"])
       else [] end);

# `Check / Release (x64) / [x64] ./ci/do_ci.sh release.test_only` ->
# `release.test_only [x64]`
def job_label:
  split(" / ")
  | last
  | (capture("^(?<arch>\\[\\w+\\]) (?<rest>.*)$") // {arch: null, rest: .})
  | .arch as $arch
  | .rest
  | if startswith("./ci/do_ci.sh ") then ltrimstr("./ci/do_ci.sh ") else . end
  | if startswith("bazel ") then ltrimstr("bazel ") else . end
  | if $arch then "\(.) \($arch)" else . end
  | gsub("\""; "'");

# The most failed jobs, and how often each failed in each week or month.
def jobs_trend($buckets):
  ([$buckets[] | .key as $bucket | .value[] | {key: ., value: $bucket}]
   | from_entries) as $bucket_of
  | ([.failures[]
      | $bucket_of[.date[:10]] as $bucket
      | .jobs[]
      | {job: job_label, $bucket}]
     | by_name(.job)
     | to_entries
     | sort_by([-(.value | length), .key])
     | .[:TREND_JOBS]) as $top
  | if ($top | length) == 0 then
      []
    else
      table(
        "Failed job";
        [$buckets[].key] + ["Total"];
        [$top[]
         | .value as $failed
         | ["`\(.key)`",
            [($buckets[].key as $bucket
              | [$failed[] | select(.bucket == $bucket)]
              | length
              | if . > 0 then tostring else "" end),
             ($failed | length | tostring)]]])
    end;

# The jobs of `failed_jobs` or `allowed_failed_jobs`, the most failed first.
def ranked:
  [to_entries[] | .key as $workflow | .value | to_entries[] | {count: .value, $workflow, job: .key}]
  | sort_by([-.count, .workflow, .job]);

# Mermaid bar chart of the most failed jobs.
def job_chart:
  if length == 0 then
    []
  else
    .[:CHART_JOBS]
    | map(. + {label: (.job | job_label)}) as $jobs
    | chart(
        RED;
        ["xychart-beta horizontal",
         "    title \"Failed jobs\"",
         # Categories have to be unique.
         "    x-axis [\($jobs
                         | map(.label as $name
                               | if ([$jobs[] | select(.label == $name)] | length) > 1 then
                                   "\"\(.label) (\(.workflow))\""
                                 else
                                   "\"\(.label)\""
                                 end)
                         | join(", "))]",
         # Mermaid picks about ten ticks, which below ten are fractions of a failure.
         "    y-axis \"Failures\" 0 --> \([$jobs[0].count, 10] | max)",
         "    bar [\($jobs | map(.count | tostring) | join(", "))]"])
  end;

def jobs_table:
  ["| Workflow | Job | Failures |",
   "|---|---|---:|",
   (.[] | "| \(.workflow) | \(.job) | \(.count) |")];

def frame_text:
  (.since[:10] | day_time) as $since
  | ({year: ($since | strftime("%Y")),
      month: ($since | strftime("%B %Y")),
      week: "week of \(.since[:10])",
      day: .since[:10]}[.period]) as $text
  | if .complete then $text else "\($text) to date" end;

def branch_summary($report; $branch):
  . as $data
  | noisy as $noisy
  | (if $report.period == "month" then
       {buckets: ($report | weeks),
        unit: "week",
        groups: ($report | weeks | map(.value |= map([.]))),
        first: "Per day, weeks from Sunday",
        cell: "day"}
     elif $report.period == "year" then
       {buckets: ($report | months),
        unit: "month",
        groups: ($report | months_of_weeks),
        first: "Per week, from Sunday",
        cell: "week"}
     else null end) as $view
  | (.failed_jobs | ranked) as $jobs
  | (.allowed_failed_jobs | ranked) as $allowed
  | ["## `\($branch)`\(.commits_pass_rate | coloured)",
     "",
     "\(.commits) commits, \(.commits_with_ci) with CI, "
     + "\(.commits_not_green) with a failed or cancelled workflow "
     + "(\(.commits_pass_rate | pct) of commits fully passed).",
     ""]
  + if .commits_with_ci == 0 then
      []
    else
      ["| Workflow | Pass | Fail | Cancelled | Pass rate |",
       "|---|---:|---:|---:|---:|",
       (.workflows | to_entries[] | .key as $name | .value | row($name)),
       (.groups | to_entries[] | .key as $name | .value | row("**\($name)/\\***")),
       (.total | row("**All jobs**")),
       ""]
      + (if $view == null then
           strip
         elif ($noisy | length) > 0 then
           # With nothing but passes these are only so many green cells.
           grid($view.groups; $view.first; $view.cell) + trend($view.buckets; $view.unit)
         else [] end)
      + (quiet | if length > 0 then ["No failures: \(join(", ")).", ""] else [] end)
      + ($jobs | job_chart)
      + (if $view then jobs_trend($view.buckets) else [] end)
      + (if ($allowed | length) > 0 then
           ["Allowed to fail, and not counted above:", ""] + ($allowed | jobs_table) + [""]
         else [] end)
      + (if ($jobs | length) > 0 then
           ["<details><summary>Failed jobs</summary>", ""]
           + ($jobs[:TOP_JOBS] | jobs_table)
           + ["", "</details>", ""]
         else [] end)
    end;

# A report as GitHub Markdown, as for a job summary.
def summary:
  . as $report
  | ["# Postsubmit CI report: \(frame_text)", ""]
  + (if ((.missing // []) | length) > 0 then
       ["No data for: \(.missing | join(", ")).", ""]
     else [] end)
  + [.branches | to_entries[] | .key as $branch | .value | branch_summary($report; $branch)[]]
  | join("\n");


# Slack

def plural($word): "\(.) \($word)" + (if . == 1 then "" else "s" end);

# The most failed of `failed_jobs` or `allowed_failed_jobs`, by short name.
def labelled:
  [to_entries[].value | to_entries[]]
  | by_name(.key | job_label)
  | to_entries
  | map({job: .key, count: ([.value[].value] | add)})
  | sort_by(-.count)
  | .[:5]
  | map("`\(.job)` (\(.count))")
  | join(", ");

# Whether there is nothing to say of a branch but that it passed.
def all_passed:
  .commits_not_green == 0
  and (noisy | length) == 0
  and .total.pending == 0
  and .total.other == 0
  and (.allowed_failed_jobs | length) == 0;

# What there is to say of a branch, other than the rates of its workflows,
# which are a table. Of one which all passed that is only that it did.
def slack_branch($branch):
  noisy as $noisy
  | quiet as $quiet
  | ("\(.commits_pass_rate | rate_cell) *\($branch)*: CI ran on \(.commits_with_ci | plural("commit")), "
     + "*\(.commits_pass_rate | if . == 100 then "100%" else pct end) fully passed*") as $passed
  | if all_passed then
      "\($passed)."
    else
      ["\($passed), \(.commits_not_green) had a failed or cancelled workflow."]
      + (if ($noisy | length) > 0 and ($quiet | length) > 0 then
           ["\($quiet | length | plural("other workflow")) had no failures."]
         else [] end)
      + (if (.failed_jobs | length) > 0 then
           ["Most failed jobs: \(.failed_jobs | labelled)"]
         else [] end)
      + (if (.allowed_failed_jobs | length) > 0 then
           ["Allowed to fail, not counted: \(.allowed_failed_jobs | labelled)"]
         else [] end)
      | join("\n")
    end;

# The workflows of a branch which were not all green, and the totals of each
# group of its workflows, as the rows of a table.
def slack_rows:
  noisy as $noisy
  | if ($noisy | length) == 0 then
      []
    else
      ([.workflows | to_entries[] | select(.key as $name | $noisy | index($name))]
       + [.groups | to_entries[] | .key |= "\(.)/* (all)"])
      | map([.key, (.value.pass_rate | pct), .value.failure, .value.cancelled])
    end;

def slack_table:
  def cell: {type: "raw_text", text: tostring};
  def head:
    {type: "rich_text",
     elements: [{type: "rich_text_section",
                 elements: [{type: "text", text: ., style: {bold: true}}]}]};
  {type: "table",
   column_settings: [{align: "left"}, {align: "right"}, {align: "right"}, {align: "right"}],
   rows: ([["Workflow", "Pass rate", "Failed", "Cancelled"] | map(head)]
          + map(map(cell)))};

# A report as the payload for Slack's `chat.postMessage`: for each branch what
# there is to say of it and a table of its workflows which failed, with a rule
# between them and, with a `$url`, a link to the rest.
def slack($channel; $url):
  def section: {type: "section", text: {type: "mrkdwn", text: .}};
  frame_text as $frame
  | [.branches | to_entries[] | select(.value.commits_with_ci > 0)] as $branches
  | {channel: $channel,
     text: "Postsubmit CI report, \($frame)",
     blocks: (
       ["*Postsubmit CI, \($frame)*"
        + (if ($branches | length) == 0 then "\nNo commits with CI." else "" end)
        | section]
       + [$branches[]
          | .key as $branch
          | .value
          | {type: "divider"},
            (slack_branch($branch) | section),
            (slack_rows | if length > 0 then slack_table else empty end)]
       + (if ($url // "") != "" then
            [{type: "divider"}, ("<\($url)|Full report>" | section)]
          else [] end))};
