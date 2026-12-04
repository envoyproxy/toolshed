# Dependency updaters

This package contains four update tools:

- `updater` for legacy `WORKSPACE` / `versions.bzl` flows
- `registry_updater` for pinned `--registry=` entries in `.bazelrc`
- `module_updater` for `bazel_dep(...)` versions in `MODULE.bazel`
- `release_date_updater` for `release_date` entries in YAML dependency metadata

## CVE scanning

[`cve_scan`](cve/README.md) scans dependency metadata against NVD CVE data,
provides a report/test target, and updates cached monthly data. See its
documentation for the dependency JSON contract and YAML configuration.

## SBOMs

`cyclonedx_sbom` writes a [CycloneDX](https://cyclonedx.org/) 1.5 JSON SBOM from the same
dependency JSON that `cve_scan` reads.

```starlark
load("@envoy_toolshed//dependency:sbom.bzl", "cyclonedx_sbom")

cyclonedx_sbom(
    name = "sbom",
    dependencies = ":dependencies",
    purl = "pkg:github/example/project@v{version}",
    reachability = ":dep-reachability",
    subject = "project",
    version_file = "//:VERSION.txt",
)
```

Each dependency with a `version` becomes a component, with what its metadata gives:

- a package URL: `pkg:github/<owner>/<repo>@<tag or commit>` for a GitHub download (the tag or
  commit that is downloaded, eg `v1.2.3`), `pkg:cargo/<name>@<version>` for a crates.io download,
  else `pkg:generic/<name>@<version>` with the download URL;
- the upstream version: a Bazel registry suffix (`.bcr.1`, `.envoy`) is dropped, and the module
  version kept as the `bazel:module_version` property;
- `cpe` (the first, of a list), unless it is `N/A`: one that only names the product
  (`cpe:2.3:a:<vendor>:<product>:*`) is made a full CPE 2.3 name with the upstream version;
- `license` (and `license_url`): an SPDX id if it is a common one, an SPDX expression if it has
  `AND`, `OR` or `WITH`, else a named license;
- a digest, from a hex `sha256` or an SRI `source.integrity`;
- `project_name`, `project_desc`, `project_url` and where it is downloaded from (`source.url`,
  or `urls`).

With `reachability` (a `dependency_reachability` map) only the dependencies reached in
production from its roots are listed, so the SBOM describes what is built into them and not
everything the workspace can fetch. A dependency is matched to the map by its key, or by its
`apparent_name` or `module_name`, or by any of its `implied_untracked_deps`: repositories with
no metadata of their own that are part of it, such as a prebuilt of it. Without it, every
dependency with a version is listed.

Dependencies that are only used to build can be left out or marked. `build_categories` lists
the categories that mean so (read from each dependency's `use_category`, or the field named by
`category_key`); a dependency with any of them is build-time. `build_time` then says what to do
with those: `omit` them (the default), list them with CycloneDX's `excluded` scope, or `include`
them as any other component.

```starlark
cyclonedx_sbom(
    name = "sbom",
    build_categories = ["build", "test_only"],
    build_time = "excluded",
    ...
)
```

The output has no serial number or timestamp, so the same input gives the same SBOM. The
`sbom/cyclonedx` jq module has the pieces (`bom`, `component`, `purl`, `reachable`) for other uses.

## Registry updater

`registry_updater` rewrites a `.bazelrc` `--registry=<url>/<sha>` pin, but it
also generates read-only runnables for resolving and checking registry SHAs.

```starlark
load("@envoy_toolshed//dependency:macros.bzl", "registry_updater")

registry_updater(
    name = "update_registry",
    bazelrc = "//:.bazelrc",
)
```

Signature:

```starlark
registry_updater(
    name,
    bazelrc,
    repo = "https://github.com/envoyproxy/bazel-registry.git",
    url = "https://raw.githubusercontent.com/envoyproxy/bazel-registry",
    branch = "main",
    release_tags = None,
    visibility = None,
    **kwargs
)
```

The macro creates three public entry points:

- `<name>` keeps the existing `write_source_files` behavior and rewrites
  `bazelrc` in place.
- `<name>.resolve` prints the resolved JSON to stdout without writing files.
- `<name>.check` reads the current pin from `bazelrc`, verifies it, and prints a
  JSON status line.

Everything remains Linux-only and `manual`-tagged. The build action behind
`<name>` is marked `local`, `no-cache`, `no-remote`, and `requires-network`,
and it uses the hermetic `//git:toolchain_type` git toolchain plus the jq
toolchain rather than host binaries.

### Build settings

`registry_updater` consumes these public build settings:

- `//dependency:registry_sha`: explicit 40-hex commit to pin. Empty resolves the
  latest target.
- `//dependency:registry_allow_unsafe`: bypass ancestor verification with a
  warning.

From a consumer repository, pass them with the toolshed repo qualifier:

```bash
bazel run @envoy_toolshed//dependency:update_registry   --@envoy_toolshed//dependency:registry_sha=0123456789abcdef0123456789abcdef01234567
```

or to bypass verification explicitly:

```bash
bazel run @envoy_toolshed//dependency:update_registry   --@envoy_toolshed//dependency:registry_sha=0123456789abcdef0123456789abcdef01234567   --@envoy_toolshed//dependency:registry_allow_unsafe=true
```

### Resolve semantics

Resolution always starts from `repo`, `url`, and `branch`; callers never pass
registry URLs on the CLI.

- If `registry_sha` is empty and `release_tags` is `None`, the target is the
  current head of `branch`.
- If `registry_sha` is empty and `release_tags` is set, the target is the
  highest matching tag, ordered with `bazel/version.jq` after stripping a
  leading `v`.
- If `registry_sha` is set, it must be a full 40-character hex SHA.

When the target differs from the current branch head, the resolver performs a
commit-only fetch of `branch` and refuses non-ancestor SHAs with exit code `2`
unless `registry_allow_unsafe=true`.

`<name>.resolve` prints:

```json
{"sha":"<40hex>","url":"<url>/<sha>","branch":"main","latest":"<40hex>","ancestor":true,"tags":["v1.2.3"],"requested":"","unsafe":false}
```

### Check semantics

`<name>.check` reads the current `--registry=<url>/<sha>` pin from `bazelrc`,
fails if that pin is absent or differs across matching lines, and prints:

```json
{"sha":"<40hex>","ancestor":true,"tags":["v1.2.3"],"latest":"<40hex>","behind":1}
```

Exit codes:

- `0`: resolved or checked successfully.
- `2`: refused SHA, missing pin, or non-ancestor pin without `allow_unsafe`.

If `allow_unsafe` is set, `.resolve` and `.check` still print JSON but emit a
`WARNING:` line on stderr when verification is bypassed.

### Consumer example

Downstream CI can layer release policy on top of `.check` output without baking
that policy into toolshed. For example, require tags on release branches but
allow untagged dev pins:

```bash
status_json="$(bazel run @envoy_toolshed//dependency:update_registry.check)"
tags="$(printf '%s\n' "${status_json}" | jq -r '.tags | join(",")')"
if [[ -z "${tags}" && "${VERSION}" != *-dev ]]; then
  echo "registry pin must point at a tagged release" >&2
  exit 1
fi
```

## Release date updater

`release_date_updater` sets the `release_date` of dependencies in YAML metadata
files (eg Envoy's `bazel/deps.yaml`), which nothing else updates when a
`bazel_dep` version is bumped:

```starlark
load("@envoy_toolshed//dependency:macros.bzl", "release_date_updater")

release_date_updater(
    name = "release_dates",
    check = ":check",
    dependencies = ":dependencies",
    metadata = [
        "//bazel:deps.yaml",
        "@envoy_api//bazel:deps.yaml",
    ],
)
```

It does not work out the dates itself: they are looked up by `check`
(`envoy.dependency.check`), which makes requests to GitHub for each dependency
that it checks. Name the dependencies to fix, and it is run on only those of
the `dependencies` JSON:

```console
$ bazel run //tools/dependency:release_dates -- fmt rules_cc
Checking the release dates of: fmt rules_cc
bazel/deps.yaml: fmt 2026-06-16 -> 2026-11-07
rules_cc: no release date to fix
Release dates: 1 updated, 0 already set
```

With no arguments every dependency is checked, which is slow, and can fail on a
rate limit or on any one request:

```console
$ bazel run //tools/dependency:release_dates
```

The dates can be given instead, in which case nothing is looked up, and `check`
and `dependencies` are not needed:

```console
$ bazel run //tools/dependency:release_dates -- fmt=2026-11-07 rules_cc=2026-11-05
```

A dependency is named by its key in the dependency JSON (which is its key in the
metadata files), or by the `module_name` that the JSON has for it, as the two
can differ. One that is in neither is an error, unless `--skip-unknown` is
given: a module that was updated need not have metadata.

```console
$ bazel run //tools/dependency:release_dates -- --skip-unknown google_benchmark rules_swift
Not in the dependencies, skipped: rules_swift
Checking the release dates of: benchmark
```

Only the `release_date` line of each dependency is changed, so comments,
quoting and ordering are left as they are. A dependency is updated in every
file that has it, and one that is in none of them is an error. If the check
fails without reporting a mismatch (eg it could not reach GitHub), that is an
error too, and nothing is changed.

## Module updater

`module_updater` reports and updates `bazel_dep` versions for a single
`MODULE.bazel`, using dependency metadata JSON plus registries discovered from a
`.bazelrc` or an explicit registry list.

```starlark
load("@envoy_toolshed//dependency:macros.bzl", "module_deps_json", "module_updater")

module_deps_json(
    name = "deps_json",
    lockfile = "//:MODULE.bazel.lock",
    module_file = "//:MODULE.bazel",
)

module_updater(
    name = "update_module",
    dependencies = ":deps_json",
    module_file = "//:MODULE.bazel",
    bazelrc = "//:.bazelrc",
)
```

Signature:

```starlark
module_updater(
    name,
    dependencies,
    module_file,
    bazelrc = None,
    registries = None,
    visibility = None,
    **kwargs
)
```

`dependencies` is a JSON map keyed by module name. Each entry needs a `version`,
and may provide a `registry` hint. `module_deps_json` takes both a
`MODULE.bazel.lock` and a `MODULE.bazel`: the dependency set and `version` come
from the `bazel_dep(...)` calls in `module_file` via hermetic `buildozer`, the
registry hint comes from the lockfile, and a `selected` field is emitted when
MVS selected a different version than the one declared in `module_file`. It
fails if the lockfile reports more than one selected version for the same
module. Dependencies with a `local_path_override(...)`, `git_override(...)`, or
`archive_override(...)` are excluded because they are not registry-resolved and
cannot be updated by this tool; `single_version_override(...)` deps are still
included.

Consumers that derive dependency JSON from the lockfile alone, such as
envoy's `@envoy_mod_graph//:deps.json`, will over-report transitive modules and
should switch to this macro.

### Report mode

Run report mode with:

```bash
bazel run //dependency:update_module -- --report
```

or write the JSON to a file:

```bash
bazel run //dependency:update_module -- --report --json-out=/tmp/report.json
```

Each dependency entry includes:

- `current`: version from the input JSON
- `current_registry`: registry hint from the input JSON when present, otherwise
  the first configured registry that serves the current version
- `registries`: map of registry URL/path to `{versions, yanked}`
- `latest_by_registry`: highest non-yanked version per serving registry
- `latest`: highest non-yanked version on `current_registry`
- `latest_any`: highest non-yanked version across all serving registries
- `update_available`: true when `latest` is newer than `current`
- `cross_registry_update_available`: true when another registry is ahead of the
  current registry

Use `--fail-on-outdated` to make report mode exit non-zero when any dependency
has a same-registry update available.

### Update mode

Update a dependency with:

```bash
bazel run //dependency:update_module -- bazel_skylib
```

or pin an explicit version:

```bash
bazel run //dependency:update_module -- protobuf=35.2.bcr.envoy
```

Several dependencies can be given at once. They are resolved from a single
registry scan and nothing is edited unless every one of them resolves, so a bad
spec leaves `MODULE.bazel` untouched. If an edit then fails, `MODULE.bazel` is
restored:

```bash
bazel run //dependency:update_module -- bazel_skylib protobuf=35.2.bcr.envoy
```

`--outdated` updates every dependency with a newer version on its current
registry, as `update_available` in the report. `--outdated=<match>` limits that
to dependencies whose current registry URL contains `<match>`, eg
`--outdated=envoyproxy/bazel-registry` to pick up everything a registry bump
made available while leaving BCR dependencies alone. Dependencies in the
dependency data that the `MODULE.bazel` does not declare are skipped with a
warning. `--outdated` cannot be combined with dependency arguments or
`--report`.

By default, updates stay on the dependency's current registry. If another
registry has a newer version, that still appears in the report, but the updater
does not silently jump registries. Use `--registry=<url>` to select another
registry explicitly.

Edits go through hermetic `buildozer` from `buildifier_prebuilt`, so the touched
call is rewritten with buildifier's normal formatting. Matching
`single_version_override(...)` blocks are updated alongside the `bazel_dep(...)`
when their `module_name` attribute exactly equals the dependency name. Comments
and overrides for other modules are ignored.

Yanked versions are rejected unless `--allow-yanked` is passed.

### Notes

- The tool operates on one `MODULE.bazel` at a time.
- Lockfile regeneration stays the caller's responsibility (for example
  `bazel mod deps --lockfile_mode=update` in consumer CI).
- This repository does not currently expose a hermetic curl toolchain, so
  `http(s)` registry fetches require `curl` on `PATH` or `CURL_BIN` to point to
  an explicit curl binary. Local directory and `file://` registries are
  supported for offline tests.
