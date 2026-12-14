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
| `#/security` | Security work: a repository's security advisories, filtered by `?state=`, `severity=`, `resolution=` and `q=`, and a page for each (`?advisory=<id>`). |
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
  the site (`junit`, `engflow`, `oncall`, `security`), or a URL or relative path to a wasm file. The
  default is every shipped plugin. A list replaces the default: a shipped plugin that is
  not listed is not loaded.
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
- `security/linked.json`: the issues and pull requests that name an advisory, written by `security linked`. It is under embargo too.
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
| `crusti-security` | `plugins/security/` | The security plugin library, for a repository's security advisories, and the `security` command. |
| `crusti-security-plugin` | `plugins/security/plugin/` | The security plugin as the wasm file the site loads. It only exports the library's plugin. |
| `crusti-sdk` | `sdk/` | What a plugin is built against: the reports and routes (`model`, `route`, `chart`, `forge`), the views (`view`), the slots (`slot`), a plugin's data (`data`), what the core has (`core`), what a plugin keeps in the browser (`store`), a file a plugin builds for the reader to save (`file`), how the core sorts, filters and searches a table (`sift`), asking other plugins (`ask`) and the ABI (`abi`). It does not depend on the core. |
| `crusti-site` | `.` | The site: `src/main.rs` starts the core, and trunk builds it from `index.html`. |

Every plugin here is built on its own and loaded by the site. A plugin's crate is browser-free and tested natively. Plugins ask each other for things by name, with JSON arguments, through the core (`crusti_sdk::ask`). JUnit asks `junit/log-mark` for what to mark a log's link with, and whichever plugin answers it does. On-call asks JUnit `junit/runs` for the runs it needs of the test results, and knows nothing of where JUnit keeps them.

A plugin does not draw. It returns a `crusti::view::View`, which is plain data naming components the core has (tables, links, charts, folds, a calendar), and the core renders it.

### Plugins built on their own

A plugin can be built on its own, as a wasm file, and loaded as the site starts, without the first page waiting for it. It is built against `crusti-sdk` only, so it carries no UI framework, and it talks to the core over a small ABI (`crusti_sdk::abi`, version 0.0.13): JSON in and out of the plugin's memory. A plugin lists the ABI versions it works with, and the core loads it only if one is compatible with its own. JUnit, EngFlow, on-call and security are built this way: `plugins.sh` builds each to `plugin-<name>-<hash>.wasm` beside the site, named for its contents as the site's own files are, and lists them in the page (`<meta name="crusti-plugins">`), ordered so each comes after the plugins it needs or wants. Trunk runs that after it builds the site.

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

A site loads the plugins its `config.json` lists (`"plugins": [...]`), or else all of those beside it, which its page lists. A plugin that is missing, is built for another ABI, or needs a plugin that is not there is left out. Plugins start in the order listed, so list a plugin after those it needs or wants: until a plugin it wants has started, it answers without it. The site works without it and says so in the footer. Each plugin's wasm file is also released on its own, as `crusti-plugin-<name>-<version>.wasm`.

### Messages and state

A view can also be acted on. A link, a row that can be picked, a control and a paging line can each carry an `Action`: a message with a name and JSON arguments, which the core sends to the plugin when the reader uses it. A control and a paging line add what was chosen to the arguments, as `value`. A control shows what the view says is chosen, so the plugin writes the choice to what it keeps and gives it back in its next view. A plugin keeps state in the browser through the core, not directly: it lists the keys it keeps, reads and writes them through the store, and is sent a message when another tab changes one. A view that reads what is kept is asked for again when it changes. On-call's task lists use both, to note which pull requests' changes have been looked at.

### Downloads

A `Download` is a button that saves a file the plugin builds when the reader presses it, and not before. A download with no text says "Download". The core asks the plugin the button's `Action` as it sends a message, and uses the answer: `{"name": "notes.txt", "mime": "text/plain", "text": "…"}`, with `"base64"` (padded, canonical) in place of `"text"` for bytes, or `{"error": "…"}`, which is said beside the button. An object with `"error"` is an error whatever else it has, and any other shape is refused. `crusti_sdk::file::File::text` and `File::bytes` make a file, and `Saved` is the answer: it writes a file larger than 8 MiB as an error, the name and type as the core would make and check them, and text whose JSON would be too long for a reply as base64, so a file the core would save always fits in a reply. The answer is not kept. If the plugin reads data it has not been given yet, it has no answer: the core fetches what it read, gives it to it and asks again. It asks up to 8 times, and waits at most 30 seconds in all for the data, stopping sooner once the plugin answers, or has no answer once all it read has arrived or could not be fetched. So a download's request should have no side effects: it may be asked up to 8 times for one press. Meanwhile the button says "Preparing…", keeps the focus, and does nothing when pressed again; a status beside it, tied to it with `aria-describedby`, says so to a screen reader, and later says why there is no file. Leaving the page drops a file that is still being prepared: nothing is saved. A reply to a download's request that is longer than the ABI's 16 MiB is refused as too long without stopping the plugin; a too-long reply to any other request still stops it.

The core saves the file from memory, without leaving the page, and frees it a minute later. It takes out of the name slashes and what looks like one, control and format characters (zero width, direction of text, tags, the soft hyphen), variation selectors, the combining grapheme joiner, Hangul fillers, line and paragraph separators, and `:*?"<>|`; makes each run of spaces one space; takes dots and spaces off both ends; puts `_` before a name Windows keeps for a device (`CON`, `PRN`, `AUX`, `NUL`, `CONIN$`, `CONOUT$`, `COM0`-`COM9`, `LPT0`-`LPT9`, with any extension); and cuts it to 128 characters and 255 bytes, keeping a short extension. A name with nothing left is `download`. It tells the browser the file's type: one that is not `type/subtype`, with optional `; name=value` parameters, each a token, or that a browser runs script in (HTML, XML and `+xml`, script, `message/rfc822`, `multipart/related`), is `application/octet-stream`. That only says what the file is, and does not make it safe to open. A file must have `text` or `base64` and not both, padded canonical base64, and at most 8 MiB, or the core says why it cannot be saved.

### Dialogs

A `Dialog` is a button that opens a modal dialog. Its `title` is the dialog's heading, and its `body` is any view, such as `Filters`, a `Download` or a `Message`. An `icon` is drawn on the button, before its text.

**Open and close.** The dialog keeps no state in the browser: its state is in the URL, like a filter's. The plugin reads the page's query and sets `open` when the dialog should show.

- The button links to `href`, the page with the dialog open. It is a link too, so it can be opened in a new tab, and a link to a page with a dialog open works in the same way.
- The close button, Escape and a click outside the dialog go to `close`, the page without it, and the focus goes back to the button. The click must start and end outside: dragging from one to the other does not close it.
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

The security plugin, at `#/security`, lists a repository's security advisories, and shows which
details each still needs before it can be published. When there is an advisories file, a shield
in the header of every page shows how many advisories are in triage or draft, and links to them.
It has a `+` or a `?` if some could not be read, as those may be too. If the file is to have
unpublished advisories and has none of any kind, it has a `?`, as they may not have been seen.
If the file has only published advisories, the shield shows no number and says why. On hover it
also warns of old advisories, whenever the list does.

### Serving it

What the plugin shows is mostly under embargo, and the site does nothing to keep it: whoever can
fetch a file can read it. So a site with anything unpublished must be served only to those who
may read all of it, and the server has to see to that for every path, the data files included.

`security linked` writes only what is under embargo. It fails without `--unpublished`, and its
file says `"unpublished": true`. `security advisories` writes a file that can be public unless
it is given `--unpublished`, and the file says which it is. `labels` needs `--unpublished` if
anything of a `security/` kind has a label, as a label names the advisory. Its file has no mark,
as the reader refuses fields it does not know.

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

A file that is JSON is read, and only its keys and values count, at any depth and if given
twice, also in a string that is itself a JSON object or list. So a report can have a commit
whose title quotes the mark. Anything else is searched as text.

It is a guard against mistakes, and does not show that a site has nothing private. It cannot see
into archives or compressed files, such as a `.tar.gz` or `.json.gz`, or text in another
encoding, such as UTF-16. It does not judge what is written in a field that can be public, such
as a summary, or anything that has neither the mark nor a label. And it knows nothing of what is
uploaded from elsewhere, or is changed after it has looked. It also fails some that are
harmless: text that is not JSON and quotes the mark or the kind, such as this README, and any
directory that is called `security` for another reason. Each file is read whole into memory, so
a very large one needs as much.

Errors go to the logs of whatever runs the commands. They say where a problem is and not what is
written there: a line and column, or the place of an entry. But with `--unpublished` `security
advisories` names an advisory it cannot read by its id, and `security linked` can name an issue
by its number, so run those where nobody else reads the logs.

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

The page of an advisory shows who is credited, and loads each person's picture from
`https://github.com/<login>.png`, whichever forge the advisories are on. So GitHub gets those
logins, from unpublished advisories too, with the reader's address, and sometimes the site's
origin as the referrer. The last two hosts of `img-src` above are for the pictures.

The page's address has, after the `#`, the id of the advisory shown, what is searched for, and
the filters. Browsers do not send that part to a server, but it is in the browser's history, in
what the browser syncs, and in any link that is copied.

### Advisories

The list shows the repository's security advisories: reported and waiting for triage, in draft,
published, closed or withdrawn. By default it shows those still open, in triage or draft, or,
from a file that has only published advisories, all of them. Above the list are dropdowns for
state, severity and resolution, and a search box. Each option but a menu's default counts what
it would list with the other filters as they are. They keep their values in the page address:
`state` (`all`, `triage`, `draft`, `published`, `closed` or `withdrawn`), `severity`,
`resolution` (`unaccepted`, `accepted`, `complete` or `resolved`; with no state asked it lists
whatever state has it), and `q` for the search of ids, CVEs and summaries. If a search finds
nothing in the state that is listed, but does in another, the page says so and links to it.

The resolution is what the advisory itself says: not yet accepted, accepted, details complete (a
draft that passes all the checks below), or resolved (published or closed). Details complete
does not say that the advisory can be published: the page does not know whether there is a fix,
whether it is merged, or where it is released. The list says so on hover, on its count of those,
and an advisory's page does on its linked pull requests. The issues and pull requests that name
an advisory are shown as they are, merged, open, in draft or closed, and change nothing else.
One that is merged may only mention the advisory, or may take a fix out again. Pull requests in
the private fork of an advisory are not in the repository's list, so they are not shown.

Each row shows the end of the advisory's id, linked to it on the forge, and its summary, linked
to its page, then its state, severity and CVSS scores, the versions affected and the version
with the fix for each package, the issues and pull requests that name it, its resolution, its
comment count, when it was last updated and its age. The severity, comments, update and age
sort, and one with no date goes last. Its labels are under its title. The resolution of a draft
is a row of squares, one for each check, each linking to the advisory on the forge and saying on
hover what it is for and what the advisory has for it. A report in triage says it is not yet
accepted, as it is accepted before work starts, and a published or closed one says it is
resolved. A draft needs a severity, a CVE, a description, a weakness, a CVSS score that is of
its severity (or one of two that is), and the ecosystem, affected versions and patched version
of each package. It also waits until everyone credited has accepted or declined; the forge
itself does not wait for this. A decline does not block it. What is missing in a row for the
severity, score or versions is a red "?".

The age is coloured by whether it is too long for the state: a report in triage is amber after a
week and red after two, and a draft is amber after three months and red after six. Ages count to
when the advisories were collected.

All three files, the advisories, the issues and pull requests (`security/linked.json`), and the
labels, are treated alike: each is loaded, or the page says that what it has is not known, and
whether it is still being fetched, is missing, could not be read, or, for the issues and pull
requests, is of another repository. Nothing is said to be none, or counted as 0, unless the file
was loaded and can have it. So from a file of only published advisories the number in draft is
not known: the list has no counts then, and one note says that, and which of the other files
there are none of. Nor is it known from one that has no advisories at all, though it is to have
those unpublished: the token may not have seen them (see below). If some advisories could not be
read, the page says how many above the counts, with the ids it has if the file is marked as
unpublished, and a count that may be short of them is followed by `+`, or is `?` for none.

The table above the list, and each advisory's page, say when each file was collected. Collect
the advisories, and the issues and pull requests, at least daily: the pages warn if either is
more than two days old, has no date, or has one more than five minutes ahead of the reader's
clock. The labels have no limit, as they are written only when they change. A site without
labels can have a `labels.json` with none, which `labels` writes from empty lists. With no such
file the page says that they are not known, as it may be one that was not uploaded.

Credits are shown with each person's picture from GitHub, which tells GitHub who is credited
(see Serving it).

Each advisory has its own page, at `#/security?advisory=<id>`, with its labels, its fields, how
many pull requests name it in each state, and the issues and pull requests that name it. The
name of each field that is checked is coloured by whether it is as it should be, and says what
is wrong on hover.

The labels are the site's (see Labels), put on the kind `security/advisory` by an advisory's id.
They are only shown: they do not change what an advisory needs.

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

### Linked issues and pull requests

`security linked --repo <owner>/<name> --unpublished` reads a repository's issues and pull
requests from the forge's API output on stdin, and writes `security/linked.json`. One is about
an advisory when its description names the advisory's GHSA id, or its CVE id once it has one,
alone or in a link; nothing else ties them. The file has the number, title and state of each,
and only the ids from its description. `--forge` is as for `security advisories`. It fails if
one of them has an `html_url` or `url` of another repository or forge, so leave those in if the
fetch is cut down. Empty input, as a failed fetch gives, fails: a repository with none gives an
empty list.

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
