<p align="center"><img src="crusti.svg" alt="crusti" height="64"></p>

crusti is a static, live-updating CI dashboard site (Leptos, built to wasm with trunk) that
reads the JSON reports of postsubmit CI from a bucket, and is served from beside them.

## Pages

Routes are in the URL fragment (`src/route.rs`), as the site is served as files.

| Route | Page |
| --- | --- |
| `#/`, `#/2026` | A year: all the branches by month, and each branch by week. |
| `#/2026/main` | A branch over a year: trends, badges, the tests that failed. |
| `#/2026-11/main`, `#/2026-11-05/main` | A branch in a month or on a day: the failed runs, filterable by workflow and job, and the failed tests (junit). |
| `#/2026-11`, `#/2026-11-05` | All branches in a month or on a day. |
| `#/runs/2026-11/main`, `#/runs/2026-11-05/main` | The commits of a branch, with their runs and tests. |
| `#/test/<package>:<target>` | A test target: when it failed, by week. |
| `#/search?q=<sha or words>` | Commits by the start of their sha, or words of their title. |
| `#/oncall` | Who is on-call, and what is to be done (`?list=<list>`); the rotation as a calendar (`?view=calendar`, or `?month=2027-01`), or the shifts (`?view=shifts`). |

The footer says when the data was last updated, and the page says when there is a newer
release of the site.

## Data

The site reads `config.json` beside it, if there is one (`src/config.rs`):

```json
{"data": "data/", "bucket": "<bucket>"}
```

`data` is where the data is, as a URL or a path from the site's (by default `../`, as when the
site is served from beside it). `bucket` is the bucket to list it with (by default the one the
site is served from, if any; otherwise `data` is listed as a local server lists a directory).

Under the data:

- `stats/month/<YYYY-MM>.json`: the report of a month.
- `junit/months/<YYYY-MM>.json`: the test results of a month.
- `stats/badge/<branch>/<name>.json`: the badges of a branch.
- `<short sha>/`: what is kept of a commit.
- `oncall/rotation.json`, `oncall/rotation.ics`, `oncall/tasks.json`: written by `oncall`.
- `manifest.json`: what keeps an open page up to date (`src/model/manifest.rs`):

```json
{"updated": "2026-12-07T20:26:00Z", "every": 900, "site": "<release>",
 "files": {"stats/month/2026-12.json": "<hash>", "stats/badge/main/status.json": "<hash>"}}
```

`updated` is when the data was last updated, and `every` how often it is, in seconds, as the
page says. An open page looks at the manifest every 30 seconds (`LOOK_MS` in
`src/app/live.rs`), as the data may be updated at any time, shown or not, so its icon keeps up;
a browser may let a page that is not shown look less often. It looks at once when it is shown
again, and what was drawn changed while it was not, and has not been drawn again since, flashes
then. `site` is the release of the site, so a page can say there is a newer one. `files` is a
hash of each file under the data, by its path; the page fetches again only those which changed.
Without a manifest, a page does not look again.

Whatever updates the data writes the manifest; crusti does not.

## oncall

`oncall` (`src/bin/oncall.rs`) is the rotation from the command line, and what whoever is
on-call has to do. It is a separate binary, not for the web. The rotation is kept as YAML.

```
oncall who <rotation.yaml> [<YYYY-MM-DD>]
oncall check <rotation.yaml>
oncall publish <rotation.yaml> <directory> [--source <url>]
oncall add <rotation.yaml> <login>
oncall replace <rotation.yaml> <login> <login>
oncall remove <rotation.yaml> <login> [--substitute <login>] [--dirty]
oncall tasks --repo <owner/name> --pulls <json> --issues <json> --deploys <json>
             --maintainers <file> --out <tasks.json> [--reviews <json>] [<rules>]
             [--now <YYYY-MM-DDTHH:MM:SSZ>]
```

- `publish` writes `rotation.json`, which the site reads, and `rotation.ics`, a calendar to
  subscribe to. `--source` is where the rotation is kept, which the site links to.
- `tasks` writes `tasks.json`: the pull requests no maintainer is assigned, those whose review
  is stalled, the issues to triage, and the runs waiting to be approved. It fetches nothing:
  each `<json>` is as `gh api --paginate` gives it, `--reviews` as `gh api graphql --paginate`
  gives it, and the maintainers are a login a line. The rules are `--skip-author <login>`
  (repeatable), `--waiting-label-prefix <prefix>`, `--owned-label <label>`, `--slo-hours`
  (24), `--slo-monday-hours` (72) and `--stalled-after-hours` (36).

`oncall` with no arguments prints the full usage.

## Local development

```sh
cargo test --locked
cargo build --release --locked --bin oncall
trunk build --release --locked --public-url ./ --dist "$SITE/ci"
./reports.sh <bucket> "$SITE"                   # the reports in a public GCS bucket, beside the site
./example.sh "$SITE" target/release/oncall      # an example rotation and tasks, if there are none
python3 -m http.server -d "$SITE" 8000          # then http://localhost:8000/ci/index.html
./look.sh "$SITE" "$PAGES" pages.yaml           # screenshot and check each page in pages.yaml
```

`trunk serve` serves the site alone, for working on the pages; it finds the data at `../`
unless a `config.json` says otherwise. `look.sh` needs `google-chrome`, `yq` and `jq`.

## Preview and release

The `site` job in `.github/workflows/rust.yml` does the above when `rust/` changes, in pull
requests and on `main`. It uploads `crusti-preview`, the site with the reports there are now
beside it (serve it with `python3 -m http.server` and open `/ci/index.html`), and
`crusti-pages`, a screenshot and the DOM of each page in `pages.yaml`.

It also packages `crusti-<version>.tar.gz`, the site alone under `ci/`, and
`oncall-<version>-amd64`, which are published with the toolshed `bins-v*` release.
