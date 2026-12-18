<p align="center"><img src="crusti.svg" alt="crusti" height="64"></p>

crusti is a static, live-updating CI dashboard site (Leptos, built to wasm with trunk) that
reads the JSON reports of postsubmit CI from a bucket, and is served from beside them.

## Pages

Routes are in the URL fragment (`core/src/route.rs`), as the site is served as files.

| Route | Page |
| --- | --- |
| `#/`, `#/2026` | A year: all the branches by month, and each branch by week. |
| `#/2026/main` | A branch over a year: trends, badges, the tests that failed. |
| `#/2026-11/main`, `#/2026-11-05/main` | A branch in a month or on a day: the failed runs, filterable by workflow and job, and the failed tests (junit). |
| `#/2026-11`, `#/2026-11-05` | All branches in a month or on a day. |
| `#/runs/2026-11/main`, `#/runs/2026-11-05/main` | The commits of a branch, with their runs and tests. |
| `#/week/2026-11-05/main`, `#/30-days/2026-11-05/main` | A branch over the 7 or 30 days to a day: its pass rate, each day, and the commits with their runs and tests. |
| `#/this-year/main`, `#/this-month/main`, `#/runs/this-month/main`, `#/this-week/main`, `#/last-30-days/main` | As those of the year, the month, or the 7 or 30 days it is today, which they stay as the date changes: to link to from where the date cannot be written. Also without the branch, but for `this-week` and `last-30-days`. |
| `#/test/<package>:<target>` | A test target: when it failed, by week. One of another repository is `#/test/@<repo>//<package>:<target>`. What in its name is not a letter, a digit or one of `-_.~/():@` is percent-encoded. |
| `#/search?q=<sha or words>` | Commits by the start of their sha, or words of their title. |
| `#/security` | Security work: a repository's security advisories, filtered by `?state=`, `severity=`, `resolution=` and `q=`, and a page for each (`?advisory=<id>`); its security releases, listed (`?view=releases`) and each on its own page (`?release=<slug>`); the patch branches they are made from (`?view=patches` or `?view=branches`, and `?branch=<name>`); and their calendar (`?view=calendar`, with `&month=2099-01`). |
| `#/oncall` | Who is on-call, and what is to be done (`?list=<list>`); the rotation as a calendar (`?view=calendar`, or `?month=2027-01`), or the shifts (`?view=shifts`). |

A branch's badges link to what they are of: CI to `#/runs/this-month/<branch>`, last week to
`#/this-week/<branch>`, and last month, which is the last 30 days, to `#/last-30-days/<branch>`.

The footer says when the data was last updated, and the page says when there is a newer
release of the site.

On `#/oncall`, each list of what is to be done is green when it is empty, amber when
something in it can wait, and red when something has waited a day or more, or the lists
could not be had or are out of date. Two lists wait longer before they are red: a stalled
pull request is red 4 days or more after it was last updated, and a run waiting for CI
approval is red after 4 days or more.
Failing on `main` lists the commits of the last 24 hours with a failed (or timed out) or
cancelled workflow, or one still queued 6 hours after it was queued (or its commit, in older
reports), as of when its report was last known to be as it is (when the reports were last
checked, if that is later than the report), as GitHub sometimes doesn't start a run and never
says so, and those of
anything permafailing, whenever they were. It is red when more than 3 of the commits it lists
had a failed workflow, counting one that was run again to a pass. Where the site has test
results, this waits for them: while they are missing or out of date the list says so
instead, and is amber. The list can be red for this with no red row, because each row is
marked by how its own jobs failed. It is also red when a job
is permafailing: the
same job failed in the latest two runs of its workflow on `main`, whatever tests failed in
each, and the workflow has run in the last 7 days, by when the run was made, as its test
results say, or else its commit or the start of its report's period, whichever is later. Runs are ordered by their ids, not their commits, from this
month's report and, as more history, last month's; one cancelled or not finished is skipped,
one tried again passed if any try did, and one whose id is not known breaks the sequence, as
does the end of last month's last report, if it is not of all of it. If which jobs failed is not known of either run, the workflow failing
in both is enough. It is amber if anything else failed, or if the data of the last 24 hours
is missing or out of date, or, if a job failed twice in a row, the test results of the last 7
days are, or if a workflow was cancelled and not run again on its commit to a pass, or didn't
start, and green otherwise. A report is only made again when something in it changes, so an
old report of this month is not out of date by itself. Whatever makes the reports writes
`stats/checked.json` (`{"checked": "<time>"}`) every time it makes one, whether or not the
report changed, and the data is out of date when that time is more than 6 hours old too. The
time is `YYYY-MM-DDTHH:MM:SSZ`, and the manifest has to list the file, or an open page does
not see it change. If the site's data has no such file, or it cannot be read, the time the
task lists were made stands in. That only works if both are made together: if the reports
alone stopped being made, the site could not tell. Each job that
failed is marked red if tests failed in it, or it failed on two runs in a row, at any time,
and amber if it failed once with no failed tests.

The header colours "on-call" by the worst of the lists of what is to be done, as the page
shows them, and red if failing on `main` is red; failures that are not red, or not all
known, play no part. On Saturdays and Sundays (UTC) what is to be done can wait, so a list
that is red because something waited too long makes "on-call" amber at most. Failing on
`main` being red still makes it red, and so does a list that is red because it is not
known: the lists could not be had, are out of date, or GitHub did not return all of one.
The lists keep their own colours. The `oncall badge` command colours the badge the same way.
It has no colour while the lists are loading.

## Preloading

The page starts fetching what the site needs while the site's own wasm is still downloading.
A small script in `index.html` fetches `config.json`, the shipped plugins (compiled as they
arrive) and the data every page needs. The core uses each result once, and fetches as before
if one is missing, failed or more than 30 seconds old. A plugin gets 30 seconds in all.

The data to preload is listed in the page. `<meta name="crusti-preload">` has the core's: the
manifest, the badges, this month's report and this year's index, plus the year's other months
on the home page if the year has no index.
`<meta name="crusti-preload-plugins">` has the plugins'. `plugins.sh` writes it from each
plugin's manifest, where `preload` lists the kinds of data every page needs (`<kind>`, or
`<kind>@last` for last month's file). Files of other months are fetched only if the
manifest lists them.

A site whose `config.json` has its own `plugins` list preloads no plugins and no plugin data.
Those load as before, once the site has started.

## Configuration

A site is what is released (the core and the plugins beside it) and a `config.json` beside
them, which says what the site is. Nothing is built for a site. Every part of the
configuration can be left out, and so can the file (`core/src/config.rs`):

```json
{"title": "Our CI", "logo": "ours.svg", "prefix": "ours",
 "plugins": ["junit", "https://example.com/plugin-mine.wasm"],
 "branches": ["main", "stable/*"],
 "data": "data/", "bucket": "<bucket>"}
```

- `title`: the site's name, shown in the header and the browser tab. The default is the title
  of `index.html`.
- `logo`: a URL or relative path to the site's logo. The browser tab icon uses it too. If the
  logo is SVG, the tab icon gets a dot showing whether CI is passing. The site reads the SVG
  to draw the dot, so a logo on another origin needs CORS headers for that. The default is the icon
  of `index.html`.
- `prefix`: the prefix for the browser storage keys of plugins (`ci` by default). Letters,
  digits, `-` and `_`. Two sites on one origin share plugin state unless their prefixes
  differ. The light or dark choice is always shared by all sites on an origin.
- `plugins`: the plugins to load, in order. Each entry is the name of a plugin shipped with
  the site (`junit`, `engflow`, `oncall`, `security`, `deps`), or a URL or relative path to a
  wasm file. The default is every shipped plugin but `deps`, which loads only on a site that
  lists it. A list replaces the default: a shipped plugin that is not listed is not loaded.
- `branches`: the order of the branches wherever they are listed, as names and globs (`*` is
  any text). A branch goes where the first entry that matches it is. Of the branches a glob
  matches, the newest version goes first: the version is the last part of the branch name,
  with or without a `v`, so `stable/*` puts `stable/1.40` before `stable/1.9`. Branches that
  nothing matches go last, by name. The default is `["main", "release/v*"]`.

A field with a bad value is ignored, and the site logs a warning in the browser console. A
`plugins` value that is not a list loads no plugins.
- `data`: where the data is, as a URL or a path from the site's (by default `../`, as when the
  site is served from beside it).
- `bucket`: the bucket to list the data with (by default the one the site is served from, if
  any; otherwise `data` is listed as a local server lists a directory).

## Data

Under the data:

- `stats/month/<YYYY-MM>.json`: the report of a month.
- `stats/year/<YYYY>.json`: the index of a year, if there is one (see below).
- `junit/months/<YYYY-MM>.json`: the test results of a month.
- `stats/badge/<branch>/<name>.json`: the badges of a branch.
- `<short sha>/`: what is kept of a commit.
- `stats/checked.json`: when the reports were last checked, if whatever makes them says.
- `oncall/rotation.json`, `oncall/rotation.ics`, `oncall/tasks.json`: written by `oncall`.
- `security/advisories.json`: a repository's security advisories, written by `security advisories`. Those not yet published are under embargo: a file that has them must only be served where nobody else can read it.
- `security/releases.json`, `security/branches.json`, `security/patches.json`: the security releases, what is on the branches they are made from, and the patches there, written by `security releases`, `security branches` and `security patches`. They are under embargo.
- `security/linked.json`: the issues and pull requests that name an advisory, written by `security linked`. It is under embargo too.
- `deps/bazel.json`: a repository's bazel modules, written by `crusti-deps bazel`.
- `manifest.json`: what keeps an open page up to date (`core/src/model/manifest.rs`):

```json
{"updated": "2026-12-07T20:26:00Z", "every": 900, "site": "<release>",
 "files": {"stats/month/2026-12.json": "<hash>", "stats/badge/main/status.json": "<hash>"}}
```

`updated` is when the data was last updated, and `every` how often it is, in seconds, as the
page says. An open page looks at the manifest every 30 seconds (`LOOK_MS` in
`core/src/app/live.rs`), as the data may be updated at any time, shown or not, so its icon keeps up;
a browser may let a page that is not shown look less often. It looks at once when it is shown
again, and what was drawn changed while it was not, and has not been drawn again since, flashes
then. `site` is the release of the site, so a page can say there is a newer one. `files` is a
hash of each file under the data, by its path; the page fetches again only those which changed.
Any hash will do for that. If it is the file's MD5 in base64, as a bucket gives it, the page also
knows that a file it fetched before the manifest is the one listed, by the file's `ETag`, and
does not fetch it a second time. The page must be able to read the `ETag`: the data is on the
site's own origin, or its server sends `Access-Control-Expose-Headers: ETag`.
Without a manifest, a page does not look again.

Whatever updates the data writes the manifest; crusti does not.

### The index of a year

The reports of a year are megabytes, and the pages of a year draw a few hundred numbers from
them. The index of a year has only what those pages read of each month
(`sdk/src/model/year.rs`): for each branch, how many commits CI ran on and how many were not
green, over the month and on each day, how the runs of each workflow concluded on each day, and
the jobs of each failed run, by the day of its commit. It also has the MD5 of each month's
report it was made from, in base64, and its `version`, which is 1. A page reads an index of
another version as if there were none.

A page of a year, and the year's line on the chart of a month, read the index, and fetch no
reports of months. A month is read from the index only if the manifest lists the same hash for
its report as the index does. Without a manifest, the index is taken to be up to date. The
report of a month that the index is out of date for, or does not have, is read in full: from
what the page already has, or else fetched, as is any month's if there is no index or it cannot
be read. While the index itself is being fetched again after it changed, the months in it that
the page has no report of are read from it as they are, so that a page left open does not fetch
a month's report in full on each update. A month page draws its year's line only from the
index, or from reports it already has: it does not fetch the year's reports for it.

`yearindex` writes the index of each year there are reports of, beside them:

```sh
cargo build --release --locked -p crusti-sdk --bin yearindex
target/release/yearindex "$DATA"    # reads $DATA/stats/month/, writes $DATA/stats/year/
```

Run it each time the reports are written, before the manifest is, so that the manifest lists
the indexes as well. The same reports give the same index, byte for byte. A report it cannot
read is left out with a warning, and the page fetches that month's report instead. The index of
a year with no reports left is removed. The page uses the index for a month only when the
manifest's hash of that month's report is the base64 MD5 of its bytes. It is released with the
other bins.

### Labels

A site can have labels of its own, and put them on things that its plugins have. Each plugin
says which kinds of its things can be labelled (`labelled` in its manifest), named for the
plugin, as `tasks/task`. A plugin that reads `crusti/labels` can ask what labels anything has,
and what has a label, whichever plugin's it is (`crusti_sdk::labels`). The site's labels are
one file, `labels.json` under the data, which the core fetches once whichever plugins read
it. List it in the manifest, as other files are, so that a page fetches it again when it
changes. A site without it has no labels.

The labels are written by hand, in YAML: each label, what it is for, and the kinds of thing it
can be put on, and then what has which, by kind and id, with who put it there and when, if
that is known:

```yaml
labels:
- name: review:ok
  about: Looked at, and nothing needs doing.
  on: [tasks/task]
  color: 2da44e                          # optional: six hex digits, as a forge writes one
given:
- kind: tasks/task
  id: T-1
  label: review:ok
  by: someone
  at: 2026-06-15
```

A label's name is lower case letters, digits, `-` and `:`, and each part between the `:`s
starts with a letter or a digit. A label's `color` is kept in `labels.json` for plugins, which can draw a label in it with a `Tag`'s `color`; the core draws no label itself. `labels` writes schema 1 when no label has a `color`, and schema 2, which has it, when one does: a reader that knows only schema 1 still reads a file with no colours, and this one reads both. An id is text: quote one that YAML would read as a number, as `id: "123"`. `labels` checks the file and writes `labels.json`:

```sh
cargo build --release --locked -p crusti-sdk --features cli --bin labels
target/release/labels < labels.yaml > "$DATA/labels.json"
```

It fails, saying where but not what is written there, if a field is not one it knows, a label is
written twice or is on no kind, a kind is not `<plugin>/<kind>`, something has a label the site
does not have, or one that is not put on its kind, or has the same label twice, if `by` is
empty, or if `at` is not a day or is after today. It also fails if a thing of a `security/` kind
has a label, such as an advisory, unless it is given `--unpublished` (see `security`). Run it
each time `labels.yaml` changes, before the manifest is written. It is released with the other
bins. A plugin can preload the labels (`crusti/labels` in its `preload`), but then a site
without them gets a failed fetch as each page loads.

## Layout

A cargo workspace of ten crates:

| Crate | Path | What it is |
|---|---|---|
| `crusti` | `core/` | The core: CI's own pages, the data and routing, and what plugins are built against. |
| `crusti-junit` | `plugins/junit/` | Test results. Built on its own and loaded by the site. This crate is its library. |
| `crusti-junit-plugin` | `plugins/junit/plugin/` | JUnit as the wasm file the site loads. It only exports the library's plugin. |
| `crusti-engflow` | `plugins/engflow/` | Marks links to logs on EngFlow. Built on its own and loaded by the site. Does nothing without JUnit. |
| `crusti-oncall` | `plugins/oncall/` | The on-call rotation and task lists, and the `oncall` command. Built on its own and loaded by the site. This crate is its library. It asks JUnit for test results if JUnit is loaded. |
| `crusti-oncall-plugin` | `plugins/oncall/plugin/` | On-call as the wasm file the site loads. It only exports the library's plugin. |
| `crusti-security` | `plugins/security/` | The security plugin library, for a repository's security advisories and security releases, and the `security` command. |
| `crusti-security-plugin` | `plugins/security/plugin/` | The security plugin as the wasm file the site loads. It only exports the library's plugin. |
| `crusti-sdk` | `sdk/` | What a plugin is built against: the reports and routes (`model`, `route`, `chart`, `forge`), the views (`view`), the slots (`slot`), a plugin's data (`data`), what the core has (`core`), what a plugin keeps in the browser (`store`), a file a plugin builds for the reader to save (`file`), how the core sorts, filters and searches a table (`sift`), asking other plugins (`ask`) and the ABI (`abi`). It does not depend on the core. |
| `crusti-site` | `.` | The site: `src/main.rs` starts the core, and trunk builds it from `index.html`. |

Every plugin here is built on its own and loaded by the site. A plugin's crate is browser-free and tested natively. Plugins ask each other for things by name, with JSON arguments, through the core (`crusti_sdk::ask`). JUnit asks `junit/log-mark` for what to mark a log's link with, and whichever plugin answers it does. On-call asks JUnit `junit/runs` for the runs it needs of the test results, and knows nothing of where JUnit keeps them.

A plugin does not draw. It returns a `crusti::view::View`, which is plain data naming components the core has (tables, links, charts, folds, a calendar), and the core renders it.

### Plugins built on their own

A plugin can be built on its own, as a wasm file, and loaded as the site starts, without the first page waiting for it. It is built against `crusti-sdk` only, so it carries no UI framework, and it talks to the core over a small ABI (`crusti_sdk::abi`, version 0.0.14): JSON in and out of the plugin's memory. A plugin lists the ABI versions it works with, and the core loads it only if one is compatible with its own. JUnit, EngFlow, on-call, security and deps are built this way: `plugins.sh` builds each to `plugin-<name>-<hash>.wasm` beside the site, named for its contents as the site's own files are, and lists them in the page (`<meta name="crusti-plugins">`), ordered so each comes after the plugins it needs or wants. Trunk runs that after it builds the site.

Such a plugin can:

- **Answer requests.** This is all EngFlow does. A plugin can also ask the other plugins a request named for itself, and ask a plugin it needs or wants a request named for that plugin.
- **Read data.** Its manifest lists the kinds of data it reads and where each is under the site's data: a directory, or one file. The plugin fetches nothing: it reads what it needs (`crusti_sdk::data`), and the core fetches the file, gives it to the plugin, and asks again whatever read it. The core gives a file again when it changes.
- **Fill slots on CI's pages.** The core asks for each slot as a request named `crusti/…` (`crusti_sdk::slot`): what to show under a month, a day or a year, a column of the table of commits, and what a search finds.
- **Have a section of the site.** Its manifest names the section, and the core asks it for each page under `#/<name>/…`. It can show something in the header of every page too (`crusti/header`).
- **Read what the core has** (`crusti_sdk::core`): the report of a month, the months that have reports, the order of the branches, the site's labels, and the time to the minute. Whatever read the time is asked again each minute.
- **Have things that can be labelled.** Its manifest lists the kinds of its things that the site's labels can be put on (`labelled`), each named for the plugin, as `tasks/task`. A plugin that reads `crusti/labels` can ask what labels anything has, and what has a label, whichever plugin's it is (`crusti_sdk::labels`).
- **Keep state in the browser** (`crusti_sdk::store`), under the keys its manifest lists. The core stores each key as `<prefix>.<plugin>.<key>`, so a plugin cannot read or write another plugin's keys. It is given what is kept as data, again when it changes in this tab or another.
- **Take messages.** Its manifest lists them in `takes`. A link, a row that can be picked, a control (`Filters`) or a paging line (`More`) in its view can carry an `Action` named for the plugin, and the core asks the plugin a request of that name when the reader uses it. Only the core sends a message: no other plugin can.
- **Give the reader a file.** A `Download` in its view is a button whose `Action` is named for the plugin and listed in `takes`. When the reader presses it, the plugin builds the file and answers with it (`crusti_sdk::file`), and the core saves it in the browser.

The core keeps each answer with the data it was worked out from, and asks again only when that data changes or a plugin arrives or stops.

A site loads the plugins its `config.json` lists (`"plugins": [...]`), or else all of those beside it that its page lists to load (`<meta name="crusti-plugins">`). A plugin shipped to load only when it is listed (`ON_REQUEST` in `plugins.sh`, which the page lists in `<meta name="crusti-plugins-on-request">`) is beside them, and loads only on a site that lists it by name. A plugin that is missing, is built for another ABI, or needs a plugin that is not there is left out. Plugins start in the order listed, so list a plugin after those it needs or wants: until a plugin it wants has started, it answers without it. The site works without it and says so in the footer. Each plugin's wasm file is also released on its own, as `crusti-plugin-<name>-<version>.wasm`.

### Messages and state

A view can also be acted on. A link, a row that can be picked, a control and a paging line can each carry an `Action`: a message with a name and JSON arguments, which the core sends to the plugin when the reader uses it. A control and a paging line add what was chosen to the arguments, as `value`. A control shows what the view says is chosen, so the plugin writes the choice to what it keeps and gives it back in its next view. A plugin keeps state in the browser through the core, not directly: it lists the keys it keeps, reads and writes them through the store, and is sent a message when another tab changes one. A view that reads what is kept is asked for again when it changes. On-call's task lists use both, to note which pull requests' changes have been looked at.

### Downloads

A `Download` is a button that saves a file the plugin builds when the reader presses it, and not before. A download with no text says "Download". The core asks the plugin the button's `Action` as it sends a message, and uses the answer: `{"name": "notes.txt", "mime": "text/plain", "text": "…"}`, with `"base64"` (padded, canonical) in place of `"text"` for bytes, or `{"error": "…"}`, which is said beside the button. An object with `"error"` is an error whatever else it has, and any other shape is refused. `crusti_sdk::file::File::text` and `File::bytes` make a file, and `Saved` is the answer: it writes a file larger than 8 MiB as an error, the name and type as the core would make and check them, and text whose JSON would be too long for a reply as base64, so a file the core would save always fits in a reply. The answer is not kept. If the plugin reads data it has not been given yet, it has no answer: the core fetches what it read, gives it to it and asks again. It asks up to 8 times, and waits at most 30 seconds in all for the data, stopping sooner once the plugin answers, or has no answer once all it read has arrived or could not be fetched. So a download's request should have no side effects: it may be asked up to 8 times for one press. Meanwhile the button says "Preparing…", keeps the focus, and does nothing when pressed again; a status beside it, tied to it with `aria-describedby`, says so to a screen reader, and later says why there is no file. Leaving the page drops a file that is still being prepared: nothing is saved. A reply to a download's request that is longer than the ABI's 16 MiB is refused as too long without stopping the plugin; a too-long reply to any other request still stops it.

The core saves the file from memory, without leaving the page, and frees it a minute later. It takes out of the name slashes and what looks like one, control and format characters (zero width, direction of text, tags, the soft hyphen), variation selectors, the combining grapheme joiner, Hangul fillers, line and paragraph separators, and `:*?"<>|`; makes each run of spaces one space; takes dots and spaces off both ends; puts `_` before a name Windows keeps for a device (`CON`, `PRN`, `AUX`, `NUL`, `CONIN$`, `CONOUT$`, `COM0`-`COM9`, `LPT0`-`LPT9`, with any extension); and cuts it to 128 characters and 255 bytes, keeping a short extension. A name with nothing left is `download`. It tells the browser the file's type: one that is not `type/subtype`, with optional `; name=value` parameters, each a token, or that a browser runs script in (HTML, XML and `+xml`, script, `message/rfc822`, `multipart/related`), is `application/octet-stream`. That only says what the file is, and does not make it safe to open. A file must have `text` or `base64` and not both, padded canonical base64, and at most 8 MiB, or the core says why it cannot be saved.

### Dialogs

A `Dialog` is a button that opens a modal dialog. Its `title` is the dialog's heading, and its `body` is any view, such as `Filters`, a `Download` or a `Message`. An `icon` is drawn on the button, before its text.

**Open and close.** The dialog keeps no state in the browser: its state is in the URL, like a filter's, but for what `asks` says below. The plugin reads the page's query and sets `open` when the dialog should show.

- The button links to `href`, the page with the dialog open. It is a link too, so it can be opened in a new tab, and a link to a page with a dialog open works in the same way.
- The close button, Escape and a click outside the dialog go to `close`, the page without it, and the focus goes back to the button. The click must start and end outside: dragging from one to the other does not close it.
- Opening it gives the focus to the first control in its body, or to its close button if it has none. If the control the reader is on goes as the body changes, the first one then has the focus.
- A `Link` with `asks` in a dialog is a button that gives the plugin that word, as `asked` beside the page's query, until the dialog closes or the reader goes to another address. The core keeps it in memory only: it is never in the URL or in history, so after a reload, or from a shared link, the dialog is as it first opens.
- `href` and `close` are places on the site, as `#/…`, and the core follows nothing else. A button with no such link is drawn disabled. A dialog with no such `close` only closes, and its button shows it again.
- The plugin is given only the page's own query, so the core adds to both links what the page's tables keep in it, such as their sort and page, unless a link says it.

**History.** A dialog adds nothing to the browser's history. Opening it with its button, changing what is in the page's address from inside it, and closing it each replace the entry the reader is on. So Back does not close a dialog: it leaves for the page before, as it would with no dialog open. A link in a dialog to another path is followed as any link is, and Back from there returns to the page with the dialog open.

**What stays.** What was chosen in a dialog with a `param`, and the page, sorting, chips and search of a table in it, stay when it closes. What was typed in a `Text` field and not yet sent is given up. When the plugin's views are drawn again, the dialog stays open, with what it shows changed.

**Which dialog it is.** A dialog and its button are known by their `text` and `title`. Two dialogs that say the same are taken for one, so a page has only one of each at a time. While a dialog is open, its `text` or its `title` can change, such as a count in it, and it stays the same dialog. Change one of them at a time: with both changed it is another dialog.

**One in another.** A dialog can have another dialog's button in it. The second is shown above the first, and closing it leaves the first open.

**Escape.** In a search box with something in it, Escape first clears the box, as browsers do, and the next Escape closes the dialog. After a link straight to a page with two dialogs open, one in the other, Chrome may close both on one Escape, if the reader has not used the page yet. The address and the page agree either way.

### Controls

`Filters` holds a row of controls: a `Choice` (a dropdown), a `Text` field, a `Check` box and a `Button`. A control with an `act` sends the plugin a message when it changes, and the plugin keeps the value and gives it back in its view. The control shows what the reader chose until a view says something else for it, and then what that says. If none does, as when the plugin did not take the value, it shows what the view says once two seconds have passed, no fetch of the data plugins and pages read is on its way (a fetch counts for its first 30 seconds; one that takes longer still finishes and is used, but no longer counts), and the reader is not on the control, so a value the plugin did not take does not stay. A view drawn again in the meantime, saying what it said before, does not change it. A `Choice`, `Text` or `Check` with a `param` keeps its value in the page address instead: changing it goes to the page with that query name set, and every paged table on the page back to its first page, and the plugin reads it back from the page's query. An empty value takes the name out. A `param` must not be empty or have a `.` or a control character in it: a control with one that does is drawn disabled. A `Check` with a `param` shows what the query says, `1` ticked and `0` clear, or its `default` when the query says nothing. Changing it writes `1` or `0`, or takes the name out when it is then as `default` says, so a box that is ticked unless the reader clears it has `default: true`. In a dialog, the fields stack as a form.

**What a control keeps.** A row of `Filters` that is at the top level of a page's or a dialog's view, and not in a `Section` or anything else, stays as the views are drawn again, whether the plugin's data changed or the reader changed a `param`:

- The row is known by its place among the rows of controls at the top level, so a line or a table added before it changes nothing. A row of controls added or taken out before it draws it afresh.
- In its row, a `Text`, `Check` or `Choice` is known by its kind and its `param`, or else its label. A `Button` is known by its place among the row's buttons, so its label can change as it is pressed.
- A control that stays keeps what the reader has typed and not yet sent, the caret and the focus, as its value, its options and the controls around it change.
- A control that is drawn afresh is given the focus back, if it says the same, but what was typed in it and not yet sent is dropped. It is never sent.

The page stays scrolled to where it is as a `param` changes.

**A choice that waits.** A choice that waits for the plugin's answer stays shown while the reader changes a `param`, or opens or closes a dialog. It is dropped when the page is of something else: another path, another value in the query of a name that no control or dialog of the page changes, or a dialog's name going from one value to another. It is also dropped when the control's `act` changes, so a control that is about one item should say which in its `act`'s arguments. That matters most when the item itself is chosen with a `param`.

**Typing, then clicking.** A click that takes the focus from a changed field makes the field's change first, and then does what was clicked:

- A link on the page to the same path keeps the change, as it was drawn before the change was made. That is so of a link that resets the filters too: the first click keeps what was just typed, and a second one resets it.
- A link in the header, or to another path, goes exactly where it says.
- A link clicked with Ctrl, Shift or another such key held opens as the page draws it after the change, so a link made from the page's query has what was just typed. A middle click opens the link as it was when it was pressed, without it. The field's change is made on the page either way.
- A `Button` sends the `act` it had when it was pressed, even if an answer changed it before the reader let go. If a change was waiting for the click, it sends the `act` it has after the change, so an "Apply" button sends what was just typed. A `Download` sends the `act` it has after the change too, so its file is for what was just typed.

### Sorting, filtering and searching a table

A table with a `sift` key can be sorted, filtered and searched by the reader, and the core does it, so a plugin only says what each row is sorted and filtered by. A key starts with the plugin's name and a `/`, as a paging key does, and has no `.` in it: a table whose key has one is drawn as though it had none.

- `head[i].sort` lets the reader sort by a column. The column needs a `name`, with no `.` in it and not starting with `-`, and no `href`: a heading that links somewhere keeps its link and does not sort. A heading that sorts shows a faint two-way arrow, or an arrow for the way it is sorted. Clicking it sorts the column the way `order` does if `order` is by it, and otherwise down for a column of numbers (`number`) and up for any other. Clicking it again sorts it the other way. Sorted up, numbers come before text, and text is compared without its case, then as it is; sorted down, that is all the other way. A row with no value is last either way. Rows with the same value are in the default order, and then in the plugin's.
- `about[row]` is an `About` for each row, by its place: `sort` has a `Key` for each column (`Text`, `Number`, or `None`), `tags` the values the row has of each facet, and `text` what a search finds it by. A number that is not finite is `None`. `About::new().sort("pear").sort(3).tag("from", "spain").text("Pear from Spain")` builds one, and a `Key` comes from text, a number, or an `Option` of either.
- `facets` are drawn above the table, each as its label and a row of chips, with how many rows each would leave, counted with the other facets and the search as they are. A chip that would leave none is dimmed. A row is shown if it has a chosen value of every facet. With `many`, the reader can choose more than one option of a facet, and a row needs any of them. With `any`, a chip first chooses all of a facet. Without one, all of a facet with `many` and more than one option shows each option chosen, and choosing one of them then takes it out. Choosing an option that is chosen takes it out: with `many` from those chosen, and otherwise back to the default, or to all if it is the default, so a facet of one option and no `any` is a chip that turns it on and off. `default` is what is chosen when the URL says nothing: an option's value, or with `many` values with `,` between. A facet needs a name with no `.` in it, not `sort`, `q` or `page`, and not the name of a facet before it, or it is not drawn. An option with no value, a value with a `,` in it, `*`, a value starting with `+`, `-` or a space, or the value of an option before it is not drawn.
- `search` is the placeholder of a search box. A row is found if each word of what is typed is in its `text`, anywhere, in any case. Without `search`, what the URL says is searched for is not taken.
- `order` is how the rows are sorted when the URL says nothing: a column's name, or `-` and its name for down.

When the facets or the search are not their defaults, a "Clear filters" link takes them back to them. How the rows are sorted stays. Following it moves the focus to the search box, or else to the first facet's first option, or else to the table. A table with no facets and no search box has nothing drawn above it.

What the reader chose is kept in the query of the URL, under the key: `<key>.sort=-price`, `<key>.<facet>=a,b`, and `<key>.q=text`. `<key>.<facet>=*` chooses all of a facet over its default. A facet with `many` and a default is written as what is added to its default and taken from it, `+a,-b`; a plain list is read as it is. Tables with the same key share what was chosen. What the URL says that the table does not have is not taken: a facet it does not have, a sort by a column it cannot be sorted by, or a search when it has no search box.

A name in the query with a `.` in it is a table's. Changing only those is not going to another page: the core sifts the tables again where they are, and draws nothing else again, nor asks the plugins again. So a plugin is not given them in `Page::query`, and what it shows cannot depend on them. `crusti_sdk::sift::state` reads what was chosen from a fragment. Sorting and the chips are links, which can be gone back through, and the one followed keeps the focus. What is searched for is put in the URL a moment after the reader stops typing, in place of what was there, and the links have it from when it is typed.

When the plugin's data changes, the table is drawn again, and the chip, heading or search box the reader was on keeps the focus, with the caret where it was. A row is noted for its flash only as it is shown, so one that changed while it was filtered out is told from how it was when it was last shown.

`current`, `picked`, `faded`, `picks` and `keys` still say rows by their place in `rows`. A paged table pages what is left. Sorting it, choosing a chip, clearing the filters and searching go to its first page: their links leave the page out, and so does what is typed when it is put in the URL. Going back goes to the page that was left, and a link to a page shows that page. When the filters leave no rows, the core says "Nothing matches.". `empty` is said only of a table that has no rows at all. A table without `sift` is drawn as it was.

A table with `paged` shows a page of its rows at a time. Its bar has first and previous page at the left, next and last at the right, and between them "Showing page [2] of 4  [20] items per page": the page it is on, which can be typed in and is gone to on Enter, or as the focus leaves it for anything but a link or a control that goes somewhere, which is where the reader goes instead, of how many pages, and how many rows a page shows, which the reader can choose of 10, 20, 50, 100 or all. On one page, or with all of them, it says how many it shows, as "Showing 15", or "Showing 15 of 40" when filters leave fewer. The page is in the query under the table's paging key, `<key>.page=2`, so going to another is a link that can be gone back through, and the first page is not written. A page past the last shows the last. The key has no `.` in it: a table whose key has one is drawn whole. How many rows a page shows is kept in the browser by the key, under the site's storage prefix as `<prefix>.crusti.rows.<key>`, apart from what plugins keep; all of them is kept only while the tab is open. Choosing another size keeps the first row of the page in view. Until the reader chooses, a page has `per_page` rows, which is one of 10, 20, 50 or 100, else 20. The bar is below the rows, and above them too for a table with `sift`; `bars` can say `bottom` or `both` instead. A bar is drawn only while there is more than one page, or more rows than 10, the smallest page, so that a smaller page can be chosen. Going to another page from the bar below scrolls the start of the table, with its filters and the bar above, into view. On a narrow screen the middle of the bar wraps. What is typed in the page box stays as the data is drawn again. Each bar is named for screen readers by its table, as "Pages of commits, above the table", from the table's `name`, or else its paging key. The lists of commits and of failed runs on the core's own pages page the same way, with bars above and below, under `commits` and `failures`, and go to their first page as their filters change. Their filters are kept in the URL in place of the page in history, page and all, so Back after a filter change goes to the page before the list, and not to the page of the list that was left.

## security

The security plugin, at `#/security`, is for security work on a repository. It has four tabs:
Advisories, which shows what each still needs before it can be published, Releases, Patches and
Calendar. When there is an advisories file, a shield
in the header of every page shows how many advisories are in triage or draft, and links to them.
It has a `+` or a `?` if some could not be read, as those may be too. If the file is to have
unpublished advisories and has none of any kind, it has a `?`, as they may not have been seen.
If the file has only published advisories, the shield shows no number and says why. On hover it
also warns of old advisories, whenever the list does.

### Serving it

What the plugin shows is mostly under embargo, and the site does nothing to keep it: whoever can
fetch a file can read it. So a site with anything unpublished must be served only to those who
may read all of it, and the server has to see to that for every path, the data files included.

`security releases`, `branches`, `patches` and `linked` write only what is under embargo. They
fail without `--unpublished`, and their files say `"unpublished": true`. `security advisories`
writes a file that can be public unless it is given `--unpublished`, and the file says which it
is. `labels` needs `--unpublished` if anything of a `security/` kind has a label, as a label names
the advisory. Its file has no mark, as the reader refuses fields it does not know.

`security check-public <dir>` is for a public site: run it on what is to be uploaded, before it
is. It looks at every file in the directory and all under it, and follows links. Everything
under a directory named `security`, at any depth and in any case, is taken to be the plugin's,
so a site cannot have another directory of that name. Of that, only an `advisories.json` passes,
and only if it is byte for byte what `security advisories` writes without `--unpublished`. Any
other file fails, whatever it is called, if it is marked as unpublished or labels a thing of a
`security/` kind. So does one that cannot be read, or a link that leads nowhere. It says which
files fail and why, and not what is in them. With no `security` directory and no `labels.json`
there is nothing to check, which fails too, as the directory is most likely the wrong one;
`--allow-none` says that there is to be none.

A file that is JSON is read for its keys and values, at any depth and if given twice, also in a
string that is itself a JSON object or list. So a report can have a commit whose title is `Set
unpublished: true in the config`. But a string or key with exactly what the commands write,
`"unpublished":true` or `"kind":"security/` with no spaces, fails, as a log in a report can have
some of a file. Anything else is searched as text.

It is a guard against mistakes, and does not show that a site has nothing private. It cannot see
into archives or compressed files, such as a `.tar.gz` or `.json.gz`, or text in another
encoding, such as UTF-16. It does not judge what is written in a field that can be public, such
as a summary, or anything that has neither the mark nor a label. So these pass outside a
`security` directory, whatever they say: the `releases.yaml` written by hand, the `.patch` files,
and the `lines` of a `patches.json` on their own. And it knows nothing of what is
uploaded from elsewhere, or is changed after it has looked. It also fails some that are
harmless: text that is not JSON and quotes the mark or the kind, such as this README, and any
directory that is called `security` for another reason. Each file is read whole into memory, so
a very large one needs as much.

Errors go to the logs of whatever runs the commands. They say where a problem is and not what is
written there: a line and column, or the place of an entry. But with `--unpublished` `security
advisories` names an advisory it cannot read by its id, and `security linked` can name an issue
by its number, and `security branches --wants` prints branches and pull requests, so run those
where nobody else reads the logs.

A private site also needs:

- an origin of its own. A page of any other site on the origin can fetch the data as the reader;
- `Cache-Control: no-store, private` on every response, so no cache keeps a copy;
- a `config.json` whose `data`, `logo` and `plugins` are on the site's own origin, and which has
  no `bucket`, so nothing is asked of another host, and no code comes from one;
- `Referrer-Policy: no-referrer`, or a link to the forge can tell it the site's origin;
- a `Content-Security-Policy` that allows only what the site uses, here on lines of its own:

```
default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval';
style-src 'self' 'unsafe-inline'; connect-src 'self';
img-src 'self' data: blob: https://github.com https://avatars.githubusercontent.com;
base-uri 'none'; form-action 'none'; frame-ancestors 'none'
```

`script-src` can have the hashes of the page's inline scripts in place of `'unsafe-inline'`.
They change with each build.

The pages show who is credited for an advisory, and who leads a release, and load each person's
picture from `https://github.com/<login>.png`, whichever forge the advisories are on. So GitHub
gets those logins, from unpublished advisories too, with the reader's address, and sometimes the
site's origin as the referrer. The last two hosts of `img-src` above are for the pictures.

The page's address has, after the `#`, the id of the advisory shown, what is searched for, and
the filters. Browsers do not send that part to a server, but it is in the browser's history, in
what the browser syncs, and in any link that is copied.

### Advisories

The list shows the repository's security advisories: reported and waiting for triage, in draft,
published, closed or withdrawn. By default it shows those still open, in triage or draft, or, from
a file that has only published advisories, all of them. Above the list are dropdowns for state,
severity and resolution, and a search box. Each option but a menu's default counts what it would
list with the other filters as they are. They keep their values in the page address: `state`
(`all`, `triage`, `draft`, `published`, `closed` or `withdrawn`), `severity`, `resolution`
(`unaccepted`, `accepted`, `complete`, `ready` or `resolved`; with no state asked it lists
whatever state has it), and `q` for the search of ids, CVEs and summaries. If a search finds
nothing in the state that is listed, but does in another, the page says so and links to it.

The resolution is what the advisory itself says: not yet accepted, accepted, details complete (a
draft that passes all the checks below), or resolved (published or closed). Details complete
does not say that the advisory can be published, as its fix may not have landed. That is for the
release it is in to say: one that is ready for its release has all that the release needs of it,
its fix on every branch included (see When a release is done). It is listed as that too,
whatever its own resolution is. Without the releases, or if not all they are made from can be
relied on, the page says that how many are ready is not known.

The issues and pull requests that name an advisory are shown as they are, merged, open, in draft
or closed, and change nothing else. One that is merged may only mention the advisory, or may take
a fix out again. Pull requests in the private fork of an advisory are not in the repository's
list, so they are not shown.

Each row shows the end of the advisory's id, linked to it on the forge, and its summary, linked to
its page, then its state, severity and CVSS scores, the versions affected and the version with the
fix for each package, the releases it is in, with whether it is ready for one that is still to
come, or that it is a candidate for or was dropped from, the issues and pull requests that name
it, its resolution, its comment count, when it was last updated and its age. The severity,
comments, update and age sort, and one with no date goes last. Its labels are under its title. The
resolution of a draft is a row of squares, one for each check, each linking to the advisory on the
forge and saying on hover what it is for and what the advisory has for it. A report in triage says
it is not yet accepted, as it is accepted before work starts, and a published or closed one says
it is resolved. A draft needs a severity, a CVE, a description, a weakness, a CVSS score that is
of its severity (or one of two that is), and the ecosystem, affected versions and patched version
of each package. It also waits until everyone credited has accepted or declined; the forge itself
does not wait for this. A decline does not block it. What is missing in a row for the severity,
score or versions is a red "?".

The age is coloured by whether it is too long for the state: a report in triage is amber after a
week and red after two, and a draft is amber after three months and red after six, but green once
its release says that its fix is on every branch that needs it. Ages count to when the
advisories were collected.

All the files, the advisories, the issues and pull requests (`security/linked.json`), the
labels, the releases, the branches and their patches, are treated alike: each is loaded, or the
pages that use it say so in one line at the top. That says what is missing from the page or may
be wrong, why, with the file's name, and what to do. Nothing is said to be none, or counted as
0, unless the file was loaded and can have it. So from a file of only published advisories the
number in draft is not known: the list has no counts then, and one note says that, and which of
the other files there are none of. Nor is it known from one that has no advisories at all,
though it is to have those unpublished: the token may not have seen them (see below). If some
advisories could not be read, the page says how many above the counts, with the ids it has if
the file is marked as unpublished, and a count that may be short of them is followed by `+`, or
is `?` for none.

The table above the list, and each advisory's page, say when each file was collected. Make all
but the labels at least daily: the pages warn if one is more than two days old, or as many as the
releases say (`fresh_days`), has no date, or has one more than five minutes ahead of the reader's
clock. The labels have no limit, as they are written only when they change. A site without
labels can have a `labels.json` with none, which `labels` writes from empty lists. With no such
file the page says that they are missing, as it may be one that was not uploaded.

Credits are shown with each person's picture from GitHub, which tells GitHub who is credited
(see Serving it).

Each advisory has its own page, at `#/security?advisory=<id>`, with its labels, its fields, how
many pull requests name it in each state, the issues and pull requests that name it, and its
place and progress in its release. The name of each field that is checked is coloured by whether
it is as it should be, and says what is wrong on hover.

The labels are the site's (see Labels), put on the kind `security/advisory` by an advisory's id.
The releases can say that some of them sign off a check, pass an advisory, or hold up its fix (see
Releases). Otherwise they are only shown.

`security advisories --repo <owner>/<name>` reads the forge API output on stdin and writes the
file the plugin reads. The forge is `https://github.com` unless `--forge https://<host>` is
given. Write the file only after the whole fetch has succeeded:

```sh
set -euo pipefail
gh api --paginate "repos/<owner>/<name>/security-advisories?per_page=100" \
    --jq 'map(.description |= ((. // "") | test("\\S")))' \
  | security advisories --repo <owner>/<name> > advisories.json.new
mv advisories.json.new <data>/security/advisories.json
```

All of an advisory that was never published is under embargo, not only its description. That
covers reported, draft and closed advisories. For a published advisory, everything the forge
does not show publicly is also under embargo: when it was reported, and credits that were not
accepted. The number of comments is left out too. By default the command keeps only published or
withdrawn advisories that have a publication date, and only their public fields. `--unpublished`
keeps them all, and then the file must only be served where nobody else can read it, never from
a public bucket.

For `--unpublished` the token has to be one that can see all the repository's advisories. The
forge gives one that cannot only those that are published, and does not say so, but leaves out
when they were reported. So the command fails with `--unpublished` if any published advisory has
no `created_at`. One is enough, even if others have it or there are drafts: the token may then
see only the advisories its owner was let in to, and nothing would show that the rest are
missing. Keep `created_at` if the fetch is cut down. Without `--unpublished` it is not needed.

That cannot be told if no published advisory is in the list. An empty list is what a repository
with no advisories gives, and also one whose advisories the token cannot see. The command writes
the file, and the pages and the shield say that there may be none or that they may not have been
seen. Likewise a list of only drafts may not be all of them. Check the token's access when
setting up a new repository.

The description is never kept. Replace it in the fetch with whether there is one, as above, so
the text is never written anywhere; given the text, the command keeps only whether there is any.
An advisory needs a description to be published, and the page checks it. A fetch that drops the
description altogether makes every advisory fail that check. The private fork, the author, the
publisher, the collaborators and teams, the vulnerable functions, and when it was closed or
withdrawn are not kept either, as no page shows them. Every other field is checked:

- Text is made plain and truncated. Control, format, tag and other invisible characters are
  dropped.
- Ids, CVEs, CWEs and logins are kept only if they have the right form, and CVSS vectors only if
  they look like one.
- The advisory link is built from the forge and the repository, not copied from the input.
- An advisory without a valid id or state is skipped. The command reports it, with its id only
  under `--unpublished`, and the file and the page show how many were skipped.
- The command fails on input that is not advisories (such as a failed fetch), on an advisory
  that links to another repository, on input where nothing can be read, and on empty input. A
  repository with no advisories gives an empty list.

### Releases

A site whose advisories are only those published, and that has no file of releases, branches or
patches, has no tabs, column or filter for them. On any other site a file that is not there is
said to be missing.

At `#/security?view=releases` the plugin lists the security releases, each linking to its page
at `#/security?release=<slug>`, with its fix lead, release manager, embargo and release days, a
square per advisory coloured by whether it is ready (and a grey one per advisory dropped), a
line of squares per branch, each linking to the patch's commit, with the line linking to its
branch, and its note. A release page shows:

- a small table of its fix lead, release manager, when its embargo starts, and its release
  date;
- a grid with one row per advisory and one column per check, each square linking to where it
  can be fixed: the advisory on the forge, its page here, the fix pull request, or the branch
  page;
- whether each branch matches the release target: its base plus the release's fixes, in
  order, and nothing else;
- above them, each file that cannot be relied on, what is wrong in the release as written, and
  that it is late, once its day has passed and it is not out;
- the advisories dropped from the release, and why;
- for a release still to come, the advisories written as its candidates, those that may yet
  join it.

A dropped advisory's or candidate's related pull requests are those whose description names its
GHSA id, or its CVE id once it has one (`security linked`), and for a dropped advisory the `fix`
written for it. Those that the release lists in its `patches` are left out, and so are issues, as
one that tracks the work can name every advisory.

#### When a release is done

A release has one verdict, worked out in one place (`verdict.rs`). Its headings, squares, numbers
and notes, the list of releases, the page of each advisory in it, the advisories list and the
Patches tab all show it.
Each thing it needs is done, in progress, not done, not known, out of date, or at odds with
something else, and says why on hover. Only what is done is green. Not done and at odds are red.
In progress, not known and out of date are amber, and the square of what is not known is grey. An
outline is for what is not needed, as on a line an advisory does not affect. A heading is as bad
as the worst of what is under it.

An advisory in a release still to come is ready when all of this is so:

- it is in draft. One in triage is not accepted yet, whatever label it has; one that is published, closed or withdrawn
  is at odds with the release;
- every check in `checks` passes, and is signed off if it has to be;
- its fix is on main, reviewed, with no `review_issues` label;
- its fix is on every other line it affects, in order, as one patch that is not
  reverted. If a patch after it is no fix, it is not known;
- the patches of each line it is on can be given out (see The patches file);
- each commit of the fix on each line has a description, and one of them names the advisory;
- it is in its place in the release.

The branches are done when all of this is so of each:

- it has the release's fixes, in order, and nothing else;
- no patch on it names an advisory or CVE that is not of the release, in its message, under that,
  in a file's name or in a line it adds (see Ids in patches);
- its patches can be given out: `patches.json` says that they apply (`applies`) on a `base` that
  is `public`, has no `problem` for it, and none of them changes nothing;
- it has every commit of its upstream, and that has every commit of what it follows, or has
  lacked one for no more than `fresh_days`;
- it passed CI on its last commit.

What is wrong in the release as written counts in both headings. The list of releases has a dot
before each release for the worse of the two, and one before each branch, with why on hover.

A release that is out is done when its advisories are published. Its branches are not tracked,
and nothing else is asked of it. It is out once its `released` day, in UTC, is there: `security
releases` refuses one that is still to come.

Nothing is done by a file that cannot be relied on, whatever it says. That is a file that:

- is not there, cannot be read, or has another schema;
- is too old, does not say when it was made, or says a time more than five minutes ahead of the
  reader's clock. It is too old `fresh_days` days after it was made, to the minute. The labels
  have no limit, as they are written only when they change;
- changed and could not be fetched again;
- is `labels.json` with no `given` list, which `labels` always writes, as what has which label is
  then not known;
- was made from other releases. `branches.json` and `patches.json` have a digest of the releases
  they were made from: the repository, the sets, and each release's lines, advisories and pull
  requests, and whether it is out. So make both again when any of that changes;
- is `patches.json`, read at other commits than `branches.json`;
- is `advisories.json` with only published advisories.

The pages warn of each by the same rule, also where no release is shown. If more than one of these
is so of a file, its line says the worst.

#### Ids in patches

A GHSA or CVE id in a patch is found in any case, and with anything or nothing between its parts:
`CVE_2099_1234`, `cve20991234`, `CVE 2099 1234`, `CVE-ID: 2099-1234`, the dashes of other scripts,
`%2D`, `&#45;` or `\u002d`, or a line's end, also within a part. So is one in quoted-printable or base64, and each
of `CVE-2099-1234/5678`. These are not found, so someone has to read the patches for them:

- an advisory that is described and not named, or an id without its `GHSA` or `CVE`;
- an id in a file that is not text, in what is compressed or encrypted, or in another encoding,
  such as hex;
- an id with letters of another script that look like its own, or that code puts together.

`labels.json` is asked for only if the releases have `signed`, `override` or `review_issues`
labels.

An `override` label passes every check of an accepted advisory, and lets it be public early. It
does not pass one that is in triage, closed or withdrawn, or a review that found issues.

The releases are written by hand in YAML. `security releases --config <releases.yaml> --unpublished`
checks the file and writes `security/releases.json`; pass `--forge https://<host>` for a forge other
than GitHub.

```yaml
# The repository the pull requests belong to.
pulls: <owner>/<name>
# The branch sets releases are made from. For each line (`main` or a release branch) a set has
# a patches branch on top of an upstream branch, which can be another set's branch.
sets:
# `source`, optional: the branch of another repository the upstream follows, for each
# branch's health. `sources`, optional: the branch to follow for lines that do not fit the
# template, by line.
- {name: fixes, branch: "fixes/{line}", upstream: "base/{line}", source: "example/widget:{line}", sources: {main: trunk}}
- {name: early, branch: "early/{line}", upstream: "fixes/{line}"}
# Optional: the grid columns, in order. Without it, every check is shown and none needs a
# sign-off: score, description, weakness, versions, credits, cve, ghsa, fix, review, lines. The
# score needs a severity as well as a CVSS vector, so `severity` is not shown unless listed. The
# ghsa, fix and review columns are drawn with the lines, as the advisory's pipeline: the ghsa
# column, headed CVE, is whether the advisory is complete. `lines` gives a column per line, with
# one headed bps after main: whether a backport for each branch the fix needs is merged into the
# release base. List ghsa, fix, review and lines in that order to read the pipeline left to
# right. A check is a name, or a
# map with a `title` and the `signed` labels that sign it off. The CVE has its own column, with
# its id once issued, so `cve` only says whether it counts towards being ready.
checks:
- {check: weakness, title: CWE, signed: ["advisory:weakness-ok", "advisory:ok"]}
- cve
- ghsa
- fix
- review
- lines                                  # one column per line, and bps after main
# Optional: labels that pass every check of an accepted advisory, whatever it still lacks.
override: [advisory:override]
# Optional: labels that say a review found issues in a fix, even one that has landed.
review_issues: [review:issues]
# Optional: the changelog, as files or directories. Each fix's commit must then name its
# advisory, by GHSA id or CVE, in the lines it adds to a file that is one of these or under one,
# as well as in its commit message.
changelog: [changelogs/current.yaml, changelogs/current]
# Optional: after how many days a file is too old (see below). From 1 to 30, and 2 if not set.
fresh_days: 2
# Optional: how many days before the target the embargo starts. A release can override it.
embargo_days: 21
releases:
- name: 2099 January
  slug: 2099-01                          # page address: lower case letters, digits and -
  set: fixes                             # optional: defaults to the first set
  target: 2099-01-20                     # optional: the expected release date
  released: 2099-01-20                   # optional: set once released, to that day; moves it to the end
  embargo_days: 14                       # optional: overrides the site default; 0 is none
  fix_lead: lead1                        # optional: forge login of who leads the fixes
  release_manager: manager1              # optional: forge login of who manages the release
  branches: ["release/v1.2", "release/v1.1"]
  patches: {main: 100, release/v1.2: 110} # optional: the pull requests that collect its patches
  note: Anything about the release.      # optional
  dates:                                 # optional: other dates for the calendar
  - {name: Distributors told, from: 2099-01-13}
  - {name: Patches frozen, from: 2099-01-16, to: 2099-01-19}
  advisories:                            # only fixes that have an advisory: each needs its ghsa
  - ghsa: GHSA-xxxx-xxxx-xxxx
    fix: 101                             # the pull request with the fix on main
    reviewed: true                       # set once rebased, reviewed and passing CI
    cve_requested: 2099-01-04            # optional: until the CVE is issued
    landed: 2099-01-05                   # optional: when the fix was merged
    backports: {release/v1.2: 102, release/v1.1: 103}
    backported: 2099-01-08               # optional: when the backports were merged
    unaffected: []                       # optional: branches that need no backport
    impact: Who is impacted.             # optional
    note: Anything else.                 # optional
  dropped:
  - ghsa: GHSA-yyyy-yyyy-yyyy
    fix: 105                             # optional: the pull request meant to fix it
    note: Why it was dropped.
  candidates:                          # optional: advisories that may yet join it
  - ghsa: GHSA-wwww-wwww-wwww
    note: Anything to say about it.      # optional
# Optional: the embargo email on each release page. The subject and body can use {release},
# {target}, {embargo} and {count}; the body also takes {advisories}, the list of advisories.
email:
  to: [distributors@example.org]
  subject: "Security release {release}, planned for {target}"
# Optional: the patch set on each release page, named <prefix>-<slug>[.<suffix>].zip. Each
# line's README can use {version}, {line}, {commit}, {archive}, {dir} and {apply}, the command
# that applies the patches as they were checked; the top README can use {release} and {archive}.
patch_set:
  prefix: widget-patches
# Optional: advisories decided not to go in any release, and why.
not_included:
- {ghsa: GHSA-zzzz-zzzz-zzzz, note: Not a vulnerability.}
```

A fix listed with no advisory, only a `title`, or with an id that is not right, is left out of
the release, whose page says so, and in the list of releases it is red; the title is not written
out. The rest of the release is still shown.

The command fails, saying where but not what is written there, on any of these: an unknown key; a
malformed id, slug, branch, date or label (apart from an advisory's id, as above); two releases
with the same name or slug; patches or a backport for a branch the release is not on; a backport
to a branch that is also marked unaffected; an advisory in two releases or twice in one; an
unknown, repeated or wrongly signed check; a date range that ends before it starts. An advisory
can be dropped from one release and added to another. Unreleased releases are listed in file
order, then released ones, newest first.

Each line's patches apply in the release's order, so the advisories go from those on the most
lines to those on the fewest: first the fixes on every line, then those on fewer. Then each
line's patches are the same series with some left out, and `git am` applies each on the one
before it. Any other order is an error in the release: an advisory with one on more lines
after it is out of order. The release's and the branches' pages say so, the release is red on the
Patches tab, and each advisory out of order is red until it is moved.

A fix on the main line's branch counts as fixed and reviewed, whatever its pull request says,
unless the advisory has one of the `review_issues` labels: a review found issues in the fix,
perhaps after it landed. Then the fix is not finished, so its review, its backports and its patch
on every line are red until the label is taken off, and so are the branches and the release. A
branch that has all it should is then `all there, 1 needs more work`. `reviewed` counts
only if nothing was fetched of its pull request's review, and `landed` and `backported` only for a
release with no branch set.

A release only knows everything its advisories need if the advisories file includes
unpublished advisories. Otherwise the page says so once, and nothing of the advisories is done.

A release names unpublished advisories, so serve its file only where nobody else can read it,
like a file of unpublished advisories.

Each release page has two buttons, and the state of their dialogs is in the page address. What is
in the patch set's fields stays there when the dialog closes.

If what a dialog makes is complete, the dialog shows it, with its options and a button that downloads
it. That is so if the release is as it should be, as its page says, and so is what the file itself
needs, below. If not, the dialog only says `Some aspects of this build are not complete`, with a red
button that makes it anyway. What is not complete is on the release's page. The button shows the same
as for one that is complete, and what is downloaded has `-not-ready` at the end of its name. The
dialog asks again the next time it is opened, and when the page is loaded again or its address is
shared, as the press is not in the address. If there is nothing to make the file from, as when a
data file is missing or cannot be read, or the release has no advisories, the dialog only says that.

**Embargo email** shows the advance notice for the release: the recipients, the subject, and a
body that lists each advisory with its CVE, summary, severity, score and versions. It downloads
as an `.eml` draft. For it to be complete, every advisory must be accepted, not public, closed or
withdrawn, and have a summary, a severity and versions; the target day must not have passed, nor the
release be out; and the advisories and the releases must be there, whole, and such that they can be
relied on (see When a release is done). No `override` label passes any of that. Only the file's name
says that it is not complete. A value that is missing is a gap in the text that can be seen, as
`[severity missing]`.
A recipient is an address, or `<name> <<address>>`, on one line.

**Patch set** builds an archive of the release's patches in the browser, from
`security/patches.json` (see The patches file). It takes a name (the release's slug by default),
a prefix (from `patch_set`), an optional suffix such as `pre1` or `post2`, and whether to add a
timestamp when there is no suffix. The archive is `<prefix>-<name>[.<suffix or
timestamp>].zip`, with a directory per branch of the release, with the `git format-patch` files
and a README that says how to apply them. A directory is named for its branch's version, as `1.2`
for `release/v1.2`, or if two would have the same name, for the whole of the branch's, as
`release-v1.2` and `lts-v1.2`. In every name in the archive, a character that Windows does not allow is
a `-`. The patches are as Git made them, to the byte.

The dialog lists each patch. For the patch set to be complete, all of this must be so too:

- the releases, `patches.json` and `branches.json` can be relied on (see When a release is
  done);
- every branch of the release is in both `patches.json` and `branches.json`, read at the same
  commits;
- each branch has patches, and they were shown to apply on a public commit;
- no two branches would still have the same directory, as `a/b` and `a-b` would. The second's has a
  number at its end;
- every patch on every branch is a fix of this release and no other, wanted on that branch, in
  order, the only one for its advisory and not reverted. So no patch set of two releases that share branches is
  complete while both are to come. The Patches tab can still say "nothing" for those branches, as its
  table is for both releases, but each patch on a branch's page says `shared branch`;
- no patch names an advisory or CVE that is not of this release, in its message, under that, in a
  file's name or in a line it adds, whichever release that is of, or none;
- every commit names its advisory, in its message or the changelog. Commits that are one fix
  together name it between them;
- every commit has a description, besides its title, trailers and references.

No label passes any of this. A patch set that is not complete has all that is wrong at the top of its
README, each reason once: what an advisory or a branch lacks, as a fix that is not there yet, issues
that a review found, or CI that fails; and what is wrong with a patch, with the commit it is of. It has
every patch of the release's branches, also those that are not the release's. A branch that has no
patches, or that is not in `patches.json`, is not in it, and that is said too. There is no patch set if
that is so of every branch, or if the release is out, as the branches then have the patches of those
after it.

### Patches

At `#/security?view=patches` the Patches tab shows the branches of unreleased releases, a table
per release, headed by the release and linking to it, with the columns lined up across them.
Each branch links to its page, with how far behind its upstream it is, its patch count, how many
of its expected fixes are there, and what is wrong: files that cannot be relied on, patches that
cannot be given out, missing fixes, fixes out of order, patches
to fold into another, fixes that do not belong on the line, patches that name other advisories, and patches from
no release. A branch that `branches.json` should have and does not is listed as not known. A branch page, at
`#/security?branch=<name>`, lists its patches in order, each linking to its commit and to the
advisory it fixes and with all that is wrong with it, and the missing fixes with their pull
requests. A release's page shows where
each advisory's fix is on each line. Fixes are expected in the order the releases are written,
then the order of their advisories. A release takes landed fixes and backports from its
branches, never from the YAML.

A fix's commit must name its advisory, by GHSA id or CVE, alone or in a link, in its commit
message, and in the lines it adds to the `changelog` if the releases name it. The commit of every
patch, also of one that fixes no advisory, must have a description: text in its message besides

- its title, also if it is there twice;
- trailers: `Signed-off-by:`, `Co-authored-by:` and any other that ends in `-by`, `Cc:`,
  `Change-Id:`, `Commit-Id:`, `Reviewed-on:`, and `Fixes: <commit> ("<title>")`;
- `(cherry picked from commit <sha>)`;
- `Backport of #<number>` or of a link, with the rest of that sentence;
- lines that only refer to advisories, issues or links, with words such as `Fixes`, `See` or
  `Security advisory`, as plain text, Markdown or RST.

Any other text is a description, however short, also on a line that refers to something. Both are
read from the messages in `patches.json`, so they are known once that is, and only if it has the
branch's commits. A fix that lacks either is red on the release, with which branch that is on. A
branch counts the fixes that are `unnamed`, the patches that are `not described`, and those whose
message was `not read`. No page shows more of a message than its title, and the words in which it
says that it undoes a patch before it.

A patch that is part of a fix only by its title, and does not name the advisory, has to be looked
at by someone before it is folded into that, as nothing here can tell whether it is part of it. Its
row on the branch's page says so.

That a patch has a file that is not text is only noted in its row, in grey. Such a file is not read
for ids.

`security branches --config <releases.yaml> --wants --unpublished` prints what to fetch, one per
line: `compare <upstream> <branch>` for each branch of an unreleased release, and `pull <number>`
for each pull request the releases name. Pass the fetched data as JSON to `security branches
--config <releases.yaml> --unpublished`, which writes `security/branches.json`:

```json
{"branches": ["<every branch of the repository>"],
 "compares": [{"base": "<upstream>", "head": "<branch>", "ahead": 2, "behind": 0,
               "commits": [{"sha": "<sha>", "subject": "<first line of its message>",
                            "ids": ["<each GHSA and CVE id its whole message names>"]}]}],
 "pulls": [{"number": 101, "title": "", "state": "open", "merged": false, "base": "<branch>",
            "merge_sha": null, "subjects": ["<first line of each of its commits>"]}]}
```

The `ids` say which advisory each commit fixes, and nothing else of its message. From the forge's
comparison of two branches, this makes `commits`. What a commit names does not count if it reverts
another of the branch, as it can quote that, but the plugin sees to it:

```sh
gh api "repos/<owner>/<repo>/compare/<upstream>...<branch>" --jq '
  [.commits[] | .commit.message as $said | {
    sha,
    subject: ($said | split("\n")[0]),
    ids: ([$said | match("\\b(GHSA(-[0-9a-z]{4}){3}|CVE-[0-9]{4}-[0-9]{4,})\\b"; "gi").string] | unique)
  }]'
```

Without `ids` they are read from `patches.json`, if that has the commit. Anything in them that is
not an id is dropped.

All that is shown above is needed, but for `ids`, `merged`, `base` and `merge_sha`. A comparison
without `behind`, as any other that lacks what is needed, is refused, as it would look up to date.
So is a source without it.

`commits` are oldest first. If there are fewer of them than `ahead`, the rest are not known, and
neither is the branch, nor whether any fix on it is still there.

With `--health` it also prints `checks <branch>` for each branch, and `source <upstream>
<repo> <branch>` for each upstream whose set has a `source`. Their answers, and a compare's
`since` and `tip`, are optional:

```json
{"compares": [{"...": "as above", "tip": "<sha of the branch's last commit>",
               "since": "<when the oldest upstream commit the branch lacks was made>"}],
 "checks": [{"branch": "<branch>", "state": "success", "sha": "<the commit it ran on>",
             "at": "<when the last complete CI run ran>"}],
 "sources": [{"upstream": "<upstream>", "repo": "<owner/repo>", "branch": "<branch>",
              "behind": 0, "since": null}]}
```

A release's branches table heads each line with a link to its branch's page, and a square for its
health: green when its last CI run passed, it has every commit of its upstream, and the upstream
has every commit of its `source`, if any; red when CI fails, a fix on it needs more work, or the
branch or its upstream has been behind for more than 5 days; amber otherwise, as when any of it
was not fetched. The upstream can be behind its `source` for `fresh_days`, counted from the oldest
commit that it lacks, as a busy branch always is a few commits ahead. Until then only the branch's
page says by how many, in grey. If `since` is not there, it is amber. A run that
passed counts only if its `sha` is the branch's last commit. That is `tip`, or the last of
`commits` if they are all there.

Every wanted branch and pull request must be present. The command says which is not by its place
among the comparisons or the pull requests that `--wants` prints. A branch or upstream that is not
in `branches` is reported as missing.

A patch is the fix of the advisory that its commit message names, by GHSA id, or by CVE once the
advisory has one, whatever its title is. Only the advisories of releases still to come on that
line count. One that names several may be the fix of each, which is not known unless its pull
request says. One that reverts another of the branch, or puts it back, can quote its message, so
what it names does not count. This comes before anything that its pull request says, so a patch that
names one advisory is not the fix of another, even if it is the merge commit of the pull request of
that.

A patch that names none of them fixes every advisory whose pull request it is: by the merge
commit, else by the title, first of those for its line, then of those for main. The match ignores
a bracketed number, a trailing full stop, case and spaces.

A fix that no patch matches that way can be on the branch as its pull request's own commits,
matched by their subjects. All of them must be there, apart from merges, fixups, reverts and those
that another advisory's pull request has too. If only some are, whether the fix is there is not
known, whatever they name, and those patches are extra. The commits of such a fix name its
advisory between them, so one of them is enough, but each needs a description. Nothing but its
title tells such a commit from another of the same title, so someone has to look at those that do
not name the advisory.

A branch has one patch for each advisory. A follow-up can be there on its own for review, and names
the same advisory, so it is part of that fix wherever it is on the branch. The fix is not finished
until they are folded into one: it is red on that branch, the row of each of its patches says which
to fold it with, and the release is not ready. The same goes for the commits of one pull request. Give
the one that they are folded into the pull request's title, as with the title of one of those
commits it counts as only some of them.

A patch undoes one before it on the branch if its title or message has `revert`, `undo`, `back out`
or `roll back`, also as `reverts`, `reverted`, `rollback` and so on, directly followed by what that
one is called:

- its sha, as `This reverts commit <sha>`;
- its pull request: `#12`, `pull request #12`, `PR #12`, `GH-12`, `owner/name#12` or its URL. On
  main, also that of a backport;
- its advisory's id;
- its whole title in quotes, as `Revert "..."`. `Reapply "..."`, or the revert of a revert, puts it
  back;
- or a list of those, also below the word or `the following commits:`.

So do `#12 was reverted`, and `safe to revert #12` or `we need to revert #12`, as those can be why it
was. A fix that is undone is not on the branch. Nothing else that a message says undoes anything, as
`does not revert #12`, `if #12 is reverted`, `Follow-up to #12` or `Remove the limit that #12 added`.
Whether such a patch takes an earlier fix out is for whoever reviews the patches.

A patch that is no fix of a release still to come on its line can undo a fix whatever it says, so
after one it is not known either whether any fix before it is still there. The page names it, and
taking it off the branch clears this. So do not add a version bump, a changelog or a change to CI
as a commit after the fixes. Put it in the upstream's own commit, under the patches, if no fix
changes the same lines, and note that the patch set does not have it. Or make it part of the fix
it belongs to. A branch that has only fixes is not affected, in whatever order they are.

Only the first line of each commit message, its ids and each pull request title are kept, so pass
no more.

The branches carry embargoed patches, so serve the file only where nobody else can read it.

### Calendar

At `#/security?view=calendar` the plugin shows a month at a time: each release's target or
release day, its embargo (from `embargo_days`, up to the day before the target), the `dates`
written on it, and CVE requests. Release days are green, and everything else is coloured by
release. Entries link to the release page, and the month's entries are also listed below.
Without a month in the address, it opens on the month of the next date of an unreleased release.

### The patches file

`security patches --config <releases.yaml> --clone <dir> --public <remote> --unpublished` writes
`security/patches.json`: the patches of each branch of an unreleased release, from a clone that
has those branches (as `origin/<branch>` or local branches). Each branch has one commit of its
upstream's own under it, and the public commit that is on is the base.

`--public` names a remote of the clone whose branches anyone can fetch, other than `origin`. A
base is public if one of them has it. The remote and `origin` both need a URL, and they must not
be of the same repository, however either is written: over https or ssh, with or without `.git`, or
in another case. So the clone needs them:

```sh
git -C <dir> remote add public <url anyone can fetch>
git -C <dir> fetch public
```

For each line it records:

- the base, and the public branch that has it;
- the commits after the upstream's tip, written by `git format-patch`, so that `git am` accepts
  them, including binary files, renames, mode changes and CRLF line ends;
- whether the patches apply: with the base checked out, `git am --keep-cr` must apply them all,
  and the files must then be the branch's, apart from the upstream's own commit;
- the patches that change nothing, which `git am` stops on.

What is wrong with a line is its problem, and then the patch set is not complete: a branch that is not in
the clone, is not on its current upstream, or has a merge or no patches; a base that is not shown
to be public; or patches that do not apply.

Make `branches.json` and `patches.json` together, from the same commits: the patch set is not
complete if they differ. A `patch_set` README should use `{apply}`, which is the command that was checked.
If it has another, the patch set's dialog warns that it was not.

Nothing in the clone changes. Git runs in a temporary repository that only its user can read,
with no configuration, hooks or notes of the clone or the user. It borrows the clone's objects,
so the clone must have all its files: one made with `--filter` may not.

### Linked issues and pull requests

`security linked --repo <owner>/<name> --unpublished` reads a repository's issues and pull
requests from the forge's API output on stdin, and writes `security/linked.json`. One is about
an advisory when its description names the advisory's GHSA id, or its CVE id once it has one,
alone or in a link; nothing else ties them. So a project can have its advisories in one
repository, and the issues and pull requests that fix them in another: give `security advisories`
the `--repo` that has the advisories, and `security linked` the one that has the issues and pull
requests. The pages call one `#12`, and say on hover which repository it is in.

The file has the number, title and state of each, and only the ids from its description.
`--forge` is as for `security advisories`. It fails if one of them has an `html_url`
or `url` of another repository or forge, so leave those in if the fetch is cut down. Empty input,
as a failed fetch gives, fails: a repository with none gives an empty list.

```sh
set -euo pipefail
gh api --paginate "repos/<owner>/<name>/issues?state=all&per_page=100" \
  | security linked --repo <owner>/<name> --unpublished > linked.json.new
mv linked.json.new <data>/security/linked.json
```

## oncall

`oncall` (`plugins/oncall/src/bin/oncall.rs`) is the rotation from the command line, and what whoever is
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
oncall badge --rotation <rotation.yaml> --tasks <tasks.json> --reports <directory>
             --out <badge.svg> [--checked <checked.json>] [--tests <directory>]
             [--avatar <image> [--avatar-of <login>]] [--now <YYYY-MM-DDTHH:MM:SSZ>]
```

- `publish` writes `rotation.json`, which the site reads, and `rotation.ics`, a calendar to
  subscribe to. `--source` is where the rotation is kept, which the site links to.
- `badge` writes who is on-call as an SVG image, for a page that can only show an image,
  such as a README. It looks like the badge in the site's header and is the same colour,
  because it reads what the site reads and works it out the same way. The reports and the
  test results are each a directory of `<YYYY-MM>.json`, as they are kept under `stats/month/`
  and `junit/months/`. The directories need this month and the month before. Give `--tests`
  if the site has test results, or the colour may differ from the site's. The image follows
  the light or dark theme of the reader's system. Its title says when it was made: an image keeps its
  colour if the job that makes it stops, so run the command as often as the data changes.
  - The avatar is a small PNG, JPEG or GIF of whoever is on-call (64 KiB at most, for example
    `https://github.com/<login>.png?size=64`). The image holds a copy. `--avatar-of` names
    whose picture it is, and the badge leaves the picture out if somebody else is on-call by
    then. A picture that cannot be used, or was cut short, is also left out.
  - The command warns about each input it cannot use. Reports or test results it cannot read
    are left out of the colour, as on the site. Task lists it cannot read make the
    badge overdue, and task lists more than 6 hours old count as overdue where they are empty,
    as on the site. This month's report counts as out of date, and what failed lately is
    left out, only if both it and the time in `--checked` (`stats/checked.json`) are more
    than 6 hours old. Without `--checked`, or if the file cannot be used, the task lists'
    time stands in, and the command warns if a file it was given cannot be used.
- `tasks` writes `tasks.json`: the pull requests no maintainer is assigned, those whose review
  is stalled, the issues to triage, and the runs waiting to be approved. It fetches nothing:
  each `<json>` is as `gh api --paginate` gives it, `--reviews` as `gh api graphql --paginate`
  gives it, and the maintainers are a login a line. If the reviews have `mergeable` and the
  latest commit's `statusCheckRollup`, each pull request's CI is shown as conflicting,
  failing, waiting (on a `--ci-waiting-check`, such as an approval, or a status still to be
  given), running (a check run hasn't finished), not run (a `--ci-required-check` of its
  branch wasn't reported, and nothing is running, so it needs kicking) or passing. Only the
  latest run of each check counts. The rules are `--skip-author <login>` (repeatable),
  `--waiting-label-prefix <prefix>`, `--owned-label <label>`, `--ci-waiting-check <name>`
  (repeatable), `--ci-required-check <branch>:<name>` (repeatable), `--slo-hours` (24),
  `--slo-monday-hours` (72) and `--stalled-after-hours` (36).

`oncall` with no arguments prints the full usage.

## deps

The deps plugin shows a repository's dependencies, as Envoy keeps them: for now, each bazel module
it depends on, under `#/deps`. The table says which version each `MODULE.bazel` file pins, what
the module is used for, when the list of dependencies says it was released and how long ago,
and which files pin it.
A module whose pins disagree is picked out, and counted in the header: two files that pin
different versions, or a file whose `single_version_override` is not the version its own
`bazel_dep` asks for. The page is laid out as the security plugin's advisories are: what there
is, then filters by state (`?state=mismatch`, which the header links to), category
(`?category=`) and a search of the module's or project's name (`?q=`), then the list a page at
a time. The header's box has a `?` when the file of modules cannot be read, and is not there on a
site that has none. What is newer, the pull requests that bump them, and the CVEs of each
branch come later (envoyproxy/toolshed#5914).

The plugin is shipped with the site, but loads only on a site whose `config.json` lists it, with
the other plugins it is to load: `{"plugins": ["junit", "engflow", "oncall", "security", "deps"]}`.

`crusti-deps` (`plugins/deps/src/bin/crusti-deps.rs`) writes the file the plugin reads, from a
checkout. Cargo keeps the name `deps` for itself. Write it beside the file it replaces and move
it there once it is written, so a failed run leaves the last good file:

```sh
crusti-deps bazel --checkout <dir> > bazel.json.new
mv bazel.json.new <data>/deps/bazel.json
```

It reads every `MODULE.bazel` in the checkout, but in directories that are hidden or that bazel
makes (`bazel-*`), and the checkout's list of its dependencies, `bazel/deps.yaml`, for what each
is and its `release_date`. The list has a module by its name, or by another name with the
module's as its `apparent_name`. Only the arguments written as strings are read: a module whose
version is not written as a string, as one in a variable is not, or is not given at all, by its
`bazel_dep` or its `single_version_override`, is shown as `?`, and is not compared with the
others. A module of the repository itself (one a file names with `module`), or one an override
takes from a path, git or an archive, is shown as `local`, `git` or `archive`, and is not
compared either. The list has no version, so its `release_date` may be of another version than
the one pinned. The table shows it as the listed release, and only of a module pinned to one
version.

## Local development

```sh
cargo test --locked
cargo build --release --locked --bin oncall --bin yearindex
./build.sh "$SITE/ci"                           # add --for-release for the release build
./reports.sh <bucket> "$SITE"                   # the reports in a public GCS bucket, beside the site
./example.sh "$SITE" target/release/oncall      # an example rotation and tasks, if there are none
target/release/yearindex "$SITE"                # the indexes of the years, beside the reports
cargo build --release --locked -p crusti-sdk --features cli --bin labels
target/release/labels < labels.yaml > "$SITE/labels.json"   # the site's labels, if it has any
python3 -m http.server --bind 127.0.0.1 -d "$SITE" 8000   # then http://127.0.0.1:8000/ci/index.html
./look.sh "$SITE" "$PAGES" pages.yaml           # screenshot and check each page in pages.yaml
```

`build.sh` runs `trunk build`. With `--for-release` it also rebuilds Rust's standard library
for size and makes a panic stop the wasm without a message. That makes the core and every
plugin smaller, and takes longer. CI gives pushes to `main` the release build, and those are
released. A pull request gets the quick build, and CI checks that it also builds as a release.
To preview a pull request as a release build, give it the `crusti:release-build` label and run
the `site` job again.

`trunk serve` serves the site alone, for working on the pages; it finds the data at `../`
unless a `config.json` says otherwise. `look.sh` needs `google-chrome`, `yq` and `jq`. The build
needs `node` (18 or later): `plugins.sh` uses it to read the plugins' manifests.

## Preview and release

The `site` job in `.github/workflows/rust.yml` does the above when `rust/` changes, in pull
requests and on `main`. It uploads `crusti-preview`, the site with the reports there are now
beside it (serve it with `python3 -m http.server --bind 127.0.0.1` and open `/ci/index.html`), and
`crusti-pages`, a screenshot and the DOM of each page in `pages.yaml`.

It also packages `crusti-<version>.tar.gz`, the site alone under `ci/`,
`oncall-<version>-amd64`, and each plugin that is built on its own as
`crusti-plugin-<name>-<version>.wasm`, which are published with the toolshed `bins-v*`
release. The plugins are in the site's tarball too, beside the site, as `ci/plugin-<name>-<hash>.wasm`.
