load("@bazel_skylib//:bzl_library.bzl", "bzl_library")
load("@bazel_skylib//rules:common_settings.bzl", "bool_flag", "string_flag")
load("@bazel_skylib//rules:diff_test.bzl", "diff_test")
load("@rules_shell//shell:sh_test.bzl", "sh_test")
load("//dependency:macros.bzl", "module_deps_json")
load("//dependency:reachability.bzl", "dependency_reachability")
load("//dependency:sbom.bzl", "cyclonedx_sbom")
load("//dependency:registry.bzl", "git_launcher", "registry_bazelrc", "registry_resolve")
load(":custom_rule_test.bzl", "custom_library_rule")
load(":fixtures.bzl", "module_updater_fixture")
load(":reachability_apparent_name_test.bzl", "apparent_name_test")
load(":reachability_config_validation_test.bzl", "reachability_config_validation_test")
load(":reachability_package_pattern_test.bzl", "reachability_package_pattern_test")
load(":reachability_test_rules.bzl", "dependency_reachability_with_bool", "dependency_reachability_with_mode")
load(":registry_test.bzl", "registry_resolve_action_test", "registry_resolve_runtime_inputs_test", "registry_resolve_toolchain_test")

sh_test(
    name = "updater_test",
    size = "small",
    srcs = ["updater_test.sh"],
    data = [
        "testdata/dependency_versions.json",
        "testdata/versions.bzl",
        "//dependency:bazel-update.sh",
        "@jq_toolchains//:resolved_toolchain",
    ],
    env = {
        "JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)",
    },
)

module_updater_fixture(
    name = "module_update_bazel_skylib",
    out = "module_update_bazel_skylib.bazel",
    args = ["bazel_skylib"],
)

module_updater_fixture(
    name = "module_report",
    out = "module_report.json",
    args = [
        "--report",
        "--json-out=$$tmpdir/report.json",
    ],
)

genrule(
    name = "module_report_normalized",
    srcs = [
        ":module_report",
        "testdata/module/report.bazelrc.template",
        "testdata/module/registry_bcr/REGISTRY_MARKER",
        "testdata/module/registry_envoy/REGISTRY_MARKER",
    ],
    outs = ["module_report.normalized.json"],
    cmd = """
set -euo pipefail
bcr_root="$$(dirname $(execpath testdata/module/registry_bcr/REGISTRY_MARKER))"
envoy_root="$$(dirname $(execpath testdata/module/registry_envoy/REGISTRY_MARKER))"
sed \
  -e "s|$$bcr_root/|REGISTRY_BCR/|g" \
  -e "s|$$envoy_root/|REGISTRY_ENVOY/|g" \
  $(execpath :module_report) | $(execpath @jq_toolchains//:resolved_toolchain) -S . > "$@"
""",
    tools = ["@jq_toolchains//:resolved_toolchain"],
)

diff_test(
    name = "module_report_test",
    file1 = ":module_report_normalized",
    file2 = "testdata/module/report.expected.json",
)

diff_test(
    name = "module_update_bazel_skylib_test",
    file1 = ":module_update_bazel_skylib",
    file2 = "testdata/module/MODULE.expected.bazel_skylib.bazel",
)

module_updater_fixture(
    name = "module_update_protobuf",
    out = "module_update_protobuf.bazel",
    args = ["protobuf"],
)

diff_test(
    name = "module_update_protobuf_test",
    file1 = ":module_update_protobuf",
    file2 = "testdata/module/MODULE.expected.protobuf.bazel",
)

module_updater_fixture(
    name = "module_update_sq",
    out = "module_update_sq.bazel",
    args = ["sq=1.5.0.envoy"],
)

diff_test(
    name = "module_update_sq_test",
    file1 = ":module_update_sq",
    file2 = "testdata/module/MODULE.expected.sq.bazel",
)

# Several dependencies in one invocation, resolved from a single registry scan.
module_updater_fixture(
    name = "module_update_multi",
    out = "module_update_multi.bazel",
    args = [
        "protobuf",
        "sq=1.5.0.envoy",
    ],
)

diff_test(
    name = "module_update_multi_test",
    file1 = ":module_update_multi",
    file2 = "testdata/module/MODULE.expected.multi.bazel",
)

# Everything outdated on registries matching the filter: protobuf and sq live on the
# envoy registry, bazel_skylib does not.
module_updater_fixture(
    name = "module_update_outdated_envoy",
    out = "module_update_outdated_envoy.bazel",
    args = ["--outdated=registry_envoy"],
)

diff_test(
    name = "module_update_outdated_envoy_test",
    file1 = ":module_update_outdated_envoy",
    file2 = "testdata/module/MODULE.expected.multi.bazel",
)

# Everything outdated: bazel_skylib goes to 1.9.0 (1.9.1 is yanked) together with its
# single_version_override; aspect_bazel_lib is outdated in the dependency data but not
# declared in MODULE.bazel, so it is skipped.
module_updater_fixture(
    name = "module_update_outdated",
    out = "module_update_outdated.bazel",
    args = ["--outdated"],
)

diff_test(
    name = "module_update_outdated_test",
    file1 = ":module_update_outdated",
    file2 = "testdata/module/MODULE.expected.outdated.bazel",
)

module_deps_json(
    name = "module_deps_json_fixture",
    lockfile = "testdata/module/MODULE.bazel.lock",
    module_file = "testdata/module/MODULE.deps_json.bazel",
)

diff_test(
    name = "module_deps_json_test",
    file1 = ":module_deps_json_fixture",
    file2 = "testdata/module/module_deps.expected.json",
)

sh_test(
    name = "release_dates_test",
    size = "small",
    srcs = ["release_dates_test.sh"],
    data = [
        "testdata/release_dates/api.yaml",
        "testdata/release_dates/dependencies.json",
        "testdata/release_dates/deps.yaml",
        "//dependency:release-dates.sh",
        "@jq_toolchains//:resolved_toolchain",
        "@yq_toolchains//:resolved_toolchain",
    ],
    env = {
        "JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)",
        "YQ_BIN": "$(rootpath @yq_toolchains//:resolved_toolchain)",
    },
)

sh_test(
    name = "module_updater_failure_test",
    size = "small",
    srcs = ["module_updater_failure_test.sh"],
    data = [
        "testdata/module/MODULE.template.bazel",
        "testdata/module/deps.template.json",
        "testdata/module/registry_bcr/REGISTRY_MARKER",
        "testdata/module/registry_bcr/modules/aspect_bazel_lib/metadata.json",
        "testdata/module/registry_bcr/modules/bazel_skylib/metadata.json",
        "testdata/module/registry_bcr/modules/protobuf/metadata.json",
        "testdata/module/registry_envoy/REGISTRY_MARKER",
        "testdata/module/registry_envoy/modules/protobuf/metadata.json",
        "testdata/module/registry_envoy/modules/sq/metadata.json",
        "testdata/module/report.bazelrc.template",
        "//dependency:module-update.sh",
        "@buildifier//:buildozer",
        "@envoy_toolshed_jq//:jq",
    ],
    env = {
        "BUILDOZER": "$(rootpath @buildifier//:buildozer)",
        "JQ_BIN": "$(rootpath @envoy_toolshed_jq//:jq)",
    },
)

sh_test(
    name = "module_updater_live_test",
    size = "medium",
    srcs = ["module_updater_live_test.sh"],
    data = [
        "//dependency:module-update.sh",
        "@envoy_toolshed_jq//:jq",
    ],
    env = {
        "JQ_BIN": "$(rootpath @envoy_toolshed_jq//:jq)",
    },
    tags = [
        "external",
        "manual",
        "requires-network",
    ],
    target_compatible_with = ["@platforms//os:linux"],
)

registry_bazelrc(
    name = "rewritten",
    bazelrc = "testdata/registry.bazelrc",
    registry = "testdata/resolved.txt",
    url = "https://raw.githubusercontent.com/envoyproxy/bazel-registry",
)

diff_test(
    name = "registry_bazelrc_test",
    file1 = ":rewritten",
    file2 = "testdata/registry.expected.bazelrc",
)

sh_test(
    name = "registry_bazelrc_failure_test",
    size = "small",
    srcs = ["registry_bazelrc_failure_test.sh"],
    data = [
        "testdata/registry.missing.bazelrc",
        "testdata/resolved.txt",
        "//dependency:registry_bazelrc.sh",
        "@jq_toolchains//:resolved_toolchain",
    ],
    env = {"JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)"},
)

git_launcher(
    name = "registry_test_git",
)

sh_test(
    name = "registry_resolve_test",
    size = "small",
    srcs = ["registry_resolve_test.sh"],
    data = [
        ":registry_test_git",
        "//dependency:registry-resolve.sh",
        "@envoy_toolshed_jq//:jq",
    ],
    env = {
        "GIT_BIN": "$(rootpath :registry_test_git)",
        "JQ_BIN": "$(rootpath @envoy_toolshed_jq//:jq)",
    },
)

registry_resolve(
    name = "resolved_registry",
    repo = "https://github.com/envoyproxy/bazel-registry.git",
    tags = ["manual"],
    url = "https://raw.githubusercontent.com/envoyproxy/bazel-registry",
)

registry_resolve_action_test(
    name = "registry_resolve_action_test",
    target_under_test = ":resolved_registry",
)

registry_resolve_runtime_inputs_test(
    name = "registry_resolve_runtime_inputs_test",
    target_under_test = ":resolved_registry",
)

registry_resolve_toolchain_test(
    name = "registry_resolve_toolchain_test",
)

sh_test(
    name = "registry_resolve_live_test",
    size = "medium",
    srcs = ["registry_resolve_live_test.sh"],
    data = [
        ":resolved_registry",
        "@jq_toolchains//:resolved_toolchain",
    ],
    env = {
        "JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)",
        "RESOLVED": "$(rootpath :resolved_registry)",
    },
    tags = [
        "external",
        "requires-network",
    ],
    target_compatible_with = ["@platforms//os:linux"],
)

filegroup(
    name = "external_consumer",
    srcs = ["@bazel_skylib//lib:paths"],
)

filegroup(
    name = "core_root",
    srcs = [":external_consumer"],
)

filegroup(
    name = "test_root",
    testonly = True,
    srcs = [
        ":external_consumer",
        "@bazel_skylib//lib:sets",
    ],
)

dependency_reachability(
    name = "reachability",
    testonly = True,
    roots = [
        ":core_root",
        ":test_root",
    ],
)

dependency_reachability(
    name = "reachability_empty_attribution_patterns",
    testonly = True,
    attribution_patterns = [],
    roots = [
        ":core_root",
        ":test_root",
    ],
)

string_flag(
    name = "reachability_mode",
    build_setting_default = "default",
    values = [
        "default",
        "extra",
    ],
)

config_setting(
    name = "reachability_mode_extra",
    flag_values = {":reachability_mode": "extra"},
)

filegroup(
    name = "variant_external_consumer",
    srcs = [
        "@bazel_skylib//lib:paths",
    ] + select({
        ":reachability_mode_extra": ["@jq_toolchains//:resolved_toolchain"],
        "//conditions:default": [],
    }),
)

filegroup(
    name = "variant_core_root",
    srcs = [":variant_external_consumer"],
)

filegroup(
    name = "variant_test_root",
    testonly = True,
    srcs = [
        ":variant_external_consumer",
        "@bazel_skylib//lib:sets",
    ],
)

dependency_reachability_with_mode(
    name = "reachability_multiconfig",
    testonly = True,
    configs = {
        "default": {},
        "extra": {"//dependency/test:reachability_mode": "extra"},
    },
    roots = [
        ":variant_core_root",
        ":variant_test_root",
    ],
)

# Config values are strings and must be converted for bool settings, which Bazel
# rejects a string for in a transition output.
bool_flag(
    name = "reachability_bool",
    build_setting_default = False,
)

config_setting(
    name = "reachability_bool_enabled",
    flag_values = {":reachability_bool": "True"},
)

filegroup(
    name = "bool_variant_root",
    srcs = select({
        ":reachability_bool_enabled": ["@jq_toolchains//:resolved_toolchain"],
        "//conditions:default": [],
    }),
)

dependency_reachability_with_bool(
    name = "reachability_bool_multiconfig",
    testonly = True,
    configs = {
        "default": {},
        "enabled": {"//dependency/test:reachability_bool": "True"},
    },
    roots = [":bool_variant_root"],
)

filegroup(
    name = "attribution_root",
    srcs = [
        "//dependency/test/transitive/ext/deep:root",
        "//dependency/test/transitive/ext/direct:root",
        "//dependency/test/transitive/ext/one:root",
        "//dependency/test/transitive/ext/two:root",
    ],
)

filegroup(
    name = "attribution_testonly_root",
    testonly = True,
    srcs = ["//dependency/test/transitive/ext/testonly:root"],
)

dependency_reachability(
    name = "reachability_attribution",
    testonly = True,
    attribution_patterns = ["//dependency/test/transitive/ext/..."],
    roots = [
        ":attribution_root",
        ":attribution_testonly_root",
    ],
)

filegroup(
    name = "attribution_variant_root",
    srcs = select({
        ":reachability_mode_extra": ["//dependency/test/transitive/ext/config_extra:root"],
        "//conditions:default": ["//dependency/test/transitive/ext/config_default:root"],
    }),
)

dependency_reachability_with_mode(
    name = "reachability_attribution_multiconfig",
    testonly = True,
    attribution_patterns = ["//dependency/test/transitive/ext/..."],
    configs = {
        "default": {},
        "extra": {"//dependency/test:reachability_mode": "extra"},
    },
    roots = [":attribution_variant_root"],
)

dependency_reachability(
    name = "reachability_attribution_excluded_baseline",
    testonly = True,
    attribution_patterns = ["//dependency/test/transitive/ext/..."],
    roots = ["//dependency/test/transitive/ext/excluded:root"],
)

dependency_reachability(
    name = "reachability_attribution_excluded",
    testonly = True,
    attribution_patterns = ["//dependency/test/transitive/ext/..."],
    excluded_patterns = ["rules_pkg*"],
    roots = ["//dependency/test/transitive/ext/excluded:root"],
)

sh_test(
    name = "reachability_test",
    size = "small",
    srcs = ["reachability_test.sh"],
    data = [
        ":reachability",
        ":reachability_attribution",
        ":reachability_attribution_multiconfig",
        ":reachability_bool_multiconfig",
        ":reachability_empty_attribution_patterns",
        ":reachability_multiconfig",
        "@jq_toolchains//:resolved_toolchain",
    ],
    env = {
        "JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)",
    },
)

# ---------------------------------------------------------------------------
# Custom-attribute traversal tests
#
# Verify that the aspect records edges carried on non-standard attribute names
# (e.g. `library`, mirroring v8_lib_no_pointer_compression) and that
# implicit/private (_-prefixed) attributes do not contribute recorded edges.
# ---------------------------------------------------------------------------

# A custom rule that carries its external dep in `library` rather than `deps`.
custom_library_rule(
    name = "custom_lib_consumer",
    library = "@bazel_skylib//lib:shell",
)

# A normal filegroup that reaches custom_lib_consumer transitively via `srcs`,
# confirming that propagation composes across mixed attribute kinds.
filegroup(
    name = "custom_lib_root",
    srcs = [":custom_lib_consumer"],
)

dependency_reachability(
    name = "custom_attr_reachability",
    testonly = True,
    roots = [":custom_lib_root"],
)

sh_test(
    name = "custom_attr_reachability_test",
    size = "small",
    srcs = ["custom_attr_reachability_test.sh"],
    data = [
        ":custom_attr_reachability",
        "@jq_toolchains//:resolved_toolchain",
    ],
    env = {
        "JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)",
    },
)

custom_library_rule(
    name = "excluded_edge_to_skylib",
    library = "@bazel_skylib//lib:paths",
)

custom_library_rule(
    name = "excluded_edge_to_rules_shell",
    library = "@rules_shell//shell:toolchain_type",
)

filegroup(
    name = "excluded_edge_root",
    srcs = [
        ":excluded_edge_to_rules_shell",
        ":excluded_edge_to_skylib",
        "@bazel_skylib//lib:sets",
    ],
)

dependency_reachability(
    name = "reachability_excluded_edge",
    testonly = True,
    excluded_edges = ["library"],
    roots = [":excluded_edge_root"],
)

dependency_reachability(
    name = "reachability_edge_and_pattern",
    testonly = True,
    excluded_edges = ["library"],
    excluded_patterns = ["bazel_skylib*"],
    roots = [":excluded_edge_root"],
)

filegroup(
    name = "pattern_root",
    srcs = [
        "@bazel_skylib//lib:paths",
        # Use a concrete rule: since Bazel 9, bash/runfiles aliases rules_shell,
        # and aspects observe the actual target's repository.
        "@bazel_tools//tools/cpp:toolchain_type",
    ],
)

dependency_reachability(
    name = "reachability_excluded_pattern",
    testonly = True,
    excluded_patterns = ["bazel_*"],
    roots = [":pattern_root"],
)

alias(
    name = "skylib_alias",
    actual = "@bazel_skylib//lib:sets",
)

filegroup(
    name = "alias_root",
    srcs = [":skylib_alias"],
)

dependency_reachability(
    name = "reachability_alias",
    testonly = True,
    roots = [":alias_root"],
)

filegroup(
    name = "apparent_exclusion_root",
    srcs = ["@apparent_excluded_repo//:direct"],
)

dependency_reachability(
    name = "reachability_apparent_exclusion_baseline",
    testonly = True,
    roots = [":apparent_exclusion_root"],
)

dependency_reachability(
    name = "reachability_apparent_exclusion",
    testonly = True,
    excluded_patterns = ["apparent_excluded_repo"],
    roots = [":apparent_exclusion_root"],
)

filegroup(
    name = "rules_pkg_root",
    srcs = ["@rules_pkg//pkg:filter_directory"],
)

dependency_reachability(
    name = "reachability_rules_pkg_transitive",
    testonly = True,
    roots = [":rules_pkg_root"],
)

dependency_reachability(
    name = "reachability_excluded_rules_pkg_transitive",
    testonly = True,
    excluded_patterns = ["rules_pkg*"],
    roots = [":rules_pkg_root"],
)

dependency_reachability(
    name = "reachability_empty_exclusions",
    testonly = True,
    roots = [":core_root"],
)

dependency_reachability(
    name = "reachability_empty_exclusions_explicit",
    testonly = True,
    excluded_edges = [],
    excluded_patterns = [],
    roots = [":core_root"],
)

sh_test(
    name = "exclusions_reachability_test",
    size = "small",
    srcs = ["exclusions_reachability_test.sh"],
    data = [
        ":reachability_alias",
        ":reachability_apparent_exclusion",
        ":reachability_apparent_exclusion_baseline",
        ":reachability_attribution_excluded",
        ":reachability_attribution_excluded_baseline",
        ":reachability_edge_and_pattern",
        ":reachability_empty_exclusions",
        ":reachability_empty_exclusions_explicit",
        ":reachability_excluded_edge",
        ":reachability_excluded_pattern",
        ":reachability_excluded_rules_pkg_transitive",
        ":reachability_rules_pkg_transitive",
        "@jq_toolchains//:resolved_toolchain",
    ],
    env = {
        "JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)",
    },
)

bzl_library(
    name = "reachability_apparent_name_test_lib",
    srcs = [
        "reachability_apparent_name_test.bzl",
        "reachability_config_validation_test.bzl",
        "reachability_package_pattern_test.bzl",
        "reachability_test_extension.bzl",
        "reachability_test_rules.bzl",
    ],
    deps = [
        "@bazel_skylib//lib:unittest",
    ],
)

bzl_library(
    name = "registry_test_lib",
    srcs = ["registry_test.bzl"],
    deps = [
        "@bazel_skylib//lib:unittest",
    ],
)

apparent_name_test(
    name = "apparent_name_test",
)

reachability_config_validation_test(
    name = "reachability_config_validation_test",
)

reachability_package_pattern_test(
    name = "reachability_package_pattern_test",
)

# SBOM of the dependencies reached in production, for a subject with its version in a file.
cyclonedx_sbom(
    name = "sbom",
    dependencies = "testdata/sbom/dependencies.json",
    description = "A widget",
    purl = "pkg:github/example/widget@v{version}",
    build_categories = ["build"],
    reachability = "testdata/sbom/reachability.json",
    subject = "widget",
    version_file = "testdata/sbom/VERSION.txt",
)

diff_test(
    name = "sbom_test",
    file1 = ":sbom",
    file2 = "testdata/sbom/expected.cdx.json",
)

# Without a reachability map every dependency with a version is listed, here with the
# build-time ones marked as not part of what is built.
cyclonedx_sbom(
    name = "sbom_all",
    build_categories = ["build"],
    build_time = "excluded",
    category_key = "kinds",
    dependencies = "testdata/sbom/dependencies.json",
    subject = "widget",
    version = "1.2.3",
)

diff_test(
    name = "sbom_all_test",
    file1 = ":sbom_all",
    file2 = "testdata/sbom/expected_all.cdx.json",
)
