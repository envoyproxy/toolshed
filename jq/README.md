# `jq/`

Reusable [`jq`](https://jqlang.org/) filter modules, shared by toolshed's own
GitHub Actions/scripts, by `bazel/` in this repo, and by any downstream repo
that wants them.

This directory is its own Bazel module, `envoy_toolshed_jq` (see
`MODULE.bazel`), consumed from `bazel/` via `local_path_override` in
`bazel/MODULE.bazel`. It has no version of its own: it is versioned and
released together with the `envoy_toolshed` module, so `MODULE.bazel`'s
`version` here always matches `bazel/VERSION.txt` and the `envoy_toolshed_jq`
`bazel_dep` pin in `bazel/MODULE.bazel`. It is published alongside
`envoy_toolshed` as `toolshed-jq-v<version>.tar.gz` on the same
`bazel-v<version>` GitHub release.

Modules keep working outside Bazel too: `./jq/run-tests.sh` runs the full
test suite against whatever `jq`/`yq` are on `PATH`, and this is what
`.github/workflows/jq.yml`'s plain (non-Bazel) job uses.

## Scope directories

Modules are grouped by *what shape of data the filter knows about*, not by
which consumer happens to call it. The directory name is the scope:

| Directory | Scope |
|---|---|
| `github/` | GitHub API / Actions / GFM-shaped input or output (`actions.jq`, `gfm.jq`) |
| `bazel/` | Bazel `aquery`/BEP/`BUILD`-shaped data (`aquery.jq`, `dep.jq`, `registry.jq`, `version.jq`) |
| `ci/` | pass rates of CI from the checks on a branch's commits, and reports of them (`checks.jq`, `runs.jq`, `report.jq`, `year.jq`, `summary.jq`, `slack.jq`) |
| `clang/` | clang tooling output (`tidy.jq`, clang-tidy stdout parsing) |
| `cve/` | NVD and CVE Program CVE matching and terminal reports (`utils.jq`, `matcher.jq`, `nvd_scan.jq`, `cna_matcher.jq`, `merge.jq`, `report.jq`) |
| `envoy/` | reserved for Envoy release/archive policy filters (not added yet) |
| root | generic helpers with no domain-specific knowledge (`args.jq`, `bash.jq`, `str.jq`, `utils.jq`, `validate.jq`) |

Root `version.jq` parses semantic or opaque dependency versions and compares
parsed objects. It is intentionally separate from `bazel/version.jq`, whose
string-based ordering follows Bazel registry conventions. `ansi.jq` provides
terminal color and style escapes.

`import`/`include` paths mirror this layout, and the import alias is always
the last path segment (the module's basename). A module must not share its
basename with its scope directory, because jq rejects import paths such as
`foo/foo`. For example:

```jq
import "github/gfm" as gfm;
import "bazel/aquery" as aquery;
import "str" as str;

gfm::collapse(aquery::frag_path($x)) | str::trim
```

`.test.yml` fixtures live under `tests/<scope>/<module>/`, mirroring the
module's own path, eg `tests/github/gfm/*.test.yml` for `github/gfm.jq`.

## Running tests

Bare, against system `jq`/`yq`:

```console
$ ./jq/run-tests.sh              # all tests
$ ./jq/run-tests.sh tests/github/gfm   # just one module's tests
```

Through Bazel, against `//:jq` (`rules_jq`'s hermetic jq, as consumers get) and
the `aspect_bazel_lib` yq toolchain:

```console
$ cd jq && bazel test //...
```

Both entry points run the exact same `run-tests.sh` and `.test.yml` files.

## CI reports

`ci/checks.jq` turns the checks on a branch's commits into pass rates per
workflow, and renders them. Nothing in it talks to GitHub: what is wanted is
asked for as requests, which something else makes, and what was returned is
given back. `actions/github/fetch` makes them, which `fetch` stands for below,
and `actions/envoy/ci/report` is all of this as an action.

```sh
import='import "ci/checks" as checks;'
# 1. The period to report on: a week, a month or a year, the one a date is in
#    or the last to have ended.
jq -n -L jq --arg date "$DATE" "$import checks::frame(\"week\"; \$date; now)" > frame.json
# 2. The branches, which takes fetching those a pattern could match.
jq -n -L jq "$import \"main,release/v*\" | checks::ref_requests(\"$REPO\")" > requests.json
fetch requests.json refs.json
jq -n -L jq --slurpfile refs refs.json \
    "$import \"main,release/v*\" | checks::branches(\$refs[0])" > branches.json
# 3. The commits of each branch in the period, with their check runs.
jq -L jq --slurpfile branches branches.json \
    "$import checks::commit_requests(\"$REPO\"; \$branches[0]; checks::CI_APP_ID)" \
    frame.json > requests.json
fetch requests.json commits.json
jq -L jq --slurpfile branches branches.json --slurpfile commits commits.json \
    "$import checks::raw(\"$REPO\"; \$branches[0]; \$commits[0])" frame.json > raw.json
# 4. The jobs of the workflow runs which failed, and the report.
jq -L jq "$import checks::job_requests" raw.json > requests.json
fetch requests.json jobs.json
jq -L jq --slurpfile jobs jobs.json \
    "$import checks::report(\$jobs[0] | checks::fetched_jobs)" raw.json > report.json
# 5. Render.
jq -r -L jq -f jq/ci/summary.jq report.json >> "$GITHUB_STEP_SUMMARY"
jq -L jq --arg channel '#ci' --arg url "$RUN_URL" -f jq/ci/slack.jq report.json > slack.json
```

A request is `{id, path, params, paged}` for the REST API, `paged` being the
key of the list in a page, or `{id, query, variables, connection}` for
GraphQL, `connection` being the path to what the query's `$cursor` pages
through. What comes back is an object of what was returned for each, by `id`.

Weeks run from Sunday to Sunday and months from the 1st, at midnight UTC, so
that reports can be compiled. A commit is in the period of its committer date,
which merging a pull request sets, so that is when it reached the branch: only
commits which are pushed directly keep an earlier one.

`raw.json` is the frame of the report and what GitHub returned, unprocessed:

```json
{"schema": 7, "repo": "envoyproxy/envoy",
 "period": "week", "frame": "2026-11-15", "complete": true,
 "generated": "2026-11-22T02:01:00Z",
 "since": "2026-11-15T00:00:00Z", "until": "2026-11-22T00:00:00Z",
 "branches": {"main": [{"sha": "...", "date": "...", "title": "...",
                        "checks": [{"name": "Envoy/Checks", "status": "COMPLETED",
                                    "conclusion": "FAILURE", "run_id": "123",
                                    "text": "..."}]}]},
 "jobs": {"123": [{"name": "...", "conclusion": "failure"}]}}
```

`period` is `day`, `week`, `month` or `year`, and `complete` is false for a period
which has not ended, which is then reported to date. A check's `status`,
`conclusion` and `text` are as the GraphQL API gives them for a check run,
and a job's `name` and `conclusion` as the REST API does. `jobs` can be in
the file, or given as `--slurpfile jobs` once fetched.

What is counted:

- Only checks requested as postsubmit for the branch. A check's text says
  what requested it (`(postsubmit/main@1e013e6)`, `(pr/49230/main@08dc2dd)`):
  a stack merged without being rewritten keeps its commit ids and so its pull
  request's checks, and a new release branch starts with the commits and
  checks of the branch it was cut from.
- Skipped checks not at all, and cancelled ones against the pass rate, but
  for those cancelled before they ran as what their workflow waits on did not
  pass (titled `<name> (completed)`), whose cause is counted elsewhere, which
  are skipped. Timed-out checks are failures; those whose workflow could not
  start are `other`.
- Jobs which are allowed to fail (`Allowed-to-fail checks failed: ...` in the
  check's text) do not fail their check, so are in no rate, and are listed
  apart.
- A branch other than `main` only if it had CI in the period.

A week's summary has a cell per commit, a month's a cell per day and rates
per week, and a year's a cell per week and rates per month.

GitHub keeps neither checks nor workflow runs for a year, so a year is
compiled from the reports of its months, which have to have been kept:

```sh
jq -s -L jq --arg repo envoyproxy/envoy --arg year 2026 -f jq/ci/year.jq months/*.json
```

Reports of other years, periods and repositories are ignored, and months with
no report are listed in `missing`. If the year's monthly reports are all for
other repositories it is an error rather than a year with every month missing,
as that is most likely the wrong `repo`. `--arg generated` overrides the time
(which decides whether the year is `complete`).

## CVE scanner

Prepare a dependency-name dictionary (values containing `cpe`, `version`, and
`release_date`) with `utils::parse_deps(.)`, then pass that JSON and a JSON
array of ignored CVE IDs as slurpfiles.

`cpe` accepts either a single CPE string or a list of CPE strings, for example
`["cpe:2.3:a:c-ares_project:c-ares:*", "cpe:2.3:a:c-ares:c-ares:*"]`.
A CVE can match any tag in the list. Null and `"N/A"` entries are ignored;
dependencies with no remaining tags are skipped. Parsed dependencies contain a
`cpes` array and a backwards-compatible `cpe` alias for its first entry. Reports
show the dependency tag that matched.

For example:

```sh
jq -L jq 'import "cve/utils" as utils; utils::parse_deps(.)' deps.json > parsed-deps.json
jq -L jq --slurpfile deps parsed-deps.json --slurpfile ignored ignored.json \
  -f jq/cve/matcher.jq nvd.json > matches.json
jq -r -L jq -f jq/cve/report.jq matches.json
```

`utils::scan($deps; $ignored)` accepts those same slurpfile arrays and reads an
NVD `{vulnerabilities: [...]}` object from its input. It returns an array of
`{id, matched: [{cpe, dep}], cve}` records. `utils::report($matches)` is the
importable rendering function; `cve/matcher.jq` and `cve/report.jq` are executable
filters, not importable modules. Matching preserves the upstream vendor/product,
version-bound, and release-date policy; it is not an evaluator of NVD's full
configuration boolean expressions.

### CVE Program records

NVD only adds CPE configurations when it analyzes a CVE, and most recently
published CVEs are unanalyzed (`Awaiting Analysis`, `Received`) or will never
be (`Deferred`), so they can never match above. `utils::scan_cna($deps;
$ignored)` (executable: `cve/cna_matcher.jq`) reads compacted CVE Program
(cvelistV5) records, `{records: [{id, assigner, published, descriptions,
metrics, affected}]}` as written by `dependency/cve:cvelist_fetch`, and
matches the CNA/ADP asserted `affected[]` entries instead:

- on `cpes`, where an entry carries them, against the dependency CPE tags, or
- on `vendor`/`product` (case-insensitively) against the dependency's
  `names`: the CPE tags, the same with any `_project` vendor suffix removed,
  and the github `owner`/`repo` of the first `github.com` url in the
  dependency's `urls`, `project_url` or `license_url`.

Versions come from the `versions[]` entries, as `lessThan` /
`lessThanOrEqual` ranges starting at `version` (a trailing `.*` on a limit
covers the rest of that series, up to the next series' lowest pre-release),
free-text constraints (`< 1.34.7`, `>= 2.0, < 2.1.3`; repeated bounds
intersect) or single versions; `versionType: git` entries (commit
ranges) and constraints that do not parse are ignored. As in the CVE record
format, the first entry covering the dependency version decides its status,
after applying that entry's `changes[]` at or below the version (the last
applicable change wins); `defaultStatus` applies when no entry covers it. The release-date policy applies as for NVD. The records returned
have the shape `{id, matched: [{affected, dep}], cve}`.

`utils::nvd_scan($deps; $ignored)` (executable: `cve/nvd_scan.jq`) returns
`{matches, analyzed}` from one pass over NVD data: the `scan` matches and the
ids of records that have CPE configurations. `utils::merge_sources(nvd; cna)`
(executable: `cve/merge.jq`, with the NVD result as `$nvd`) unions the two
match sets by id: each result carries `sources`, each matched dependency a
`source`, `cve` is the NVD record where there is one (else the CVE Program
record, also kept as `cna`), and CVE Program only matches record
`nvd_analyzed`. Deps are indexed by their candidate names, so the CNA pass
costs little more than parsing the records. `utils::report` labels each
matched dependency with its source, notes NVD's state for CVE Program only
matches, and counts by source in the summary.

## Consuming from Bazel

### `toolshed_jq`

`defs.bzl`'s `toolshed_jq()` runs jq at build time through
[`rules_jq`](../rules_jq): a `jq_binary` over this module's `jq_library`
(`//:library`), run by a genrule that writes `out` (default `<name>.json`). Any
filter can `import`/`include` the scoped modules above. `args` follow the filter
and get genrule expansions such as `$(location)`; `srcs` follow `args`, and with
none jq runs with `--null-input`.

Rules using `rules_jq` directly can depend on `@envoy_toolshed_jq//:library`.

```starlark
load("@envoy_toolshed_jq//:defs.bzl", "toolshed_jq")

toolshed_jq(
    name = "notice",
    srcs = ["event.json"],
    filter = """
        import "github/actions" as github;
        github::log_bubble({title: "hi", message: "hello"})
    """,
)
```

Consumers outside this repo pull it in as any other `bazel_dep`, pinned to
whatever `envoy_toolshed`'s current release version is (see
`bazel/VERSION.txt`):

```starlark
bazel_dep(name = "envoy_toolshed_jq", version = "<envoy_toolshed version>")
```

(`bazel/MODULE.bazel` instead uses `local_path_override(module_name =
"envoy_toolshed_jq", path = "../jq")`, since `jq/` lives in the same repo.)

### `@envoy_toolshed_jq//:jq`

jq with the modules importable, for scripts and actions that run jq
themselves: use it in place of the toolchain jq, with no `-L`, eg
`"$JQ_BIN" -n 'import "str" as str; "  x  " | str::trim'`. It is a
pass-through `rules_jq` `jq_binary`, so add it to `data` (or `tools`) and pass
its `$(rlocationpath)`/`$(execpath)`.

### `jq_module_test`

`defs.bzl`'s `jq_module_test()` wraps one `tests/<scope>/<module>/`
directory's `.test.yml` cases as an `sh_test`, running `run-tests.sh` with
`JQ_BIN` pointed at `//:jq` and `YQ_BIN` at the aspect yq toolchain:

```starlark
load("@envoy_toolshed_jq//:defs.bzl", "jq_module_test")

jq_module_test(
    name = "test_github_gfm",
    module = "github/gfm",
)
```

See `jq/BUILD` for the full set of `jq_module_test` targets exercised by
`bazel test //...` in this directory.
