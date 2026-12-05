load("@bazel_skylib//rules:common_settings.bzl", "string_flag")
load("@rules_python//python:defs.bzl", "py_library")
load("@rules_shell//shell:sh_binary.bzl", "sh_binary")
load("@rules_shell//shell:sh_test.bzl", "sh_test")
load("//sphinx:sphinx.bzl", "sphinx_generated_sources", "sphinx_html", "sphinx_sources", "sphinx_sources_tar")
load(":sphinx_test.bzl", "failure_test", "source_paths_test", "tree")

# Files at their paths under `root`.
sphinx_sources(
    name = "root",
    srcs = [
        "root/conf.py",
        "root/index.rst",
        "root/version_history/v1.2/v1.2.3.rst",
        "root/versions.yaml",
    ],
    strip_prefix = "root",
)

# A file somewhere else, with `strip_prefix` from the root of the repo.
sphinx_sources(
    name = "api",
    srcs = ["root/extra/more.rst"],
    prefix = "api",
    strip_prefix = "/sphinx/test/root/extra",
)

tree(name = "tree")

# The contents of a directory (tree artifact), in `generated`.
sphinx_sources(
    name = "generated",
    srcs = [":tree"],
    prefix = "generated",
    strip_prefix = "tree",
)

# And at the root.
sphinx_sources(
    name = "generated_root",
    srcs = [":tree"],
    strip_prefix = "tree",
)

genrule(
    name = "archive_tar",
    srcs = ["root/extra/more.rst"],
    outs = ["archive.tar"],
    cmd = "tar -chf $@ -C $$(dirname $(location root/extra/more.rst)) more.rst",
)

# The contents of a tarball, in `archived`.
sphinx_sources(
    name = "archive",
    archives = [":archive_tar"],
    prefix = "archived",
)

sh_binary(
    name = "generate",
    srcs = ["generate.sh"],
)

# What a tool writes, in `made`.
sphinx_generated_sources(
    name = "made",
    srcs = ["root/extra/more.rst"],
    args = ["$(location root/extra/more.rst)"],
    prefix = "made",
    tool = ":generate",
)

# A file in a directory that the tree artifact provides, and the other sources.
sphinx_sources(
    name = "sources",
    srcs = ["root/extra/more.rst"],
    prefix = "generated",
    strip_prefix = "root",
    deps = [
        ":api",
        ":archive",
        ":generated",
        ":generated_root",
        ":made",
        ":root",
    ],
)

source_paths_test(
    name = "source_paths_test",
    expected = {
        "": "sphinx/test/tree",
        "api/more.rst": "sphinx/test/root/extra/more.rst",
        "archived": "sphinx/test/archive.tar",
        "conf.py": "sphinx/test/root/conf.py",
        "generated": "sphinx/test/tree",
        "generated/extra/more.rst": "sphinx/test/root/extra/more.rst",
        "index.rst": "sphinx/test/root/index.rst",
        "made": "sphinx/test/made",
        "version_history/v1.2/v1.2.3.rst": "sphinx/test/root/version_history/v1.2/v1.2.3.rst",
        "versions.yaml": "sphinx/test/root/versions.yaml",
    },
    expected_kinds = {
        "": "d",
        "archived": "t",
        "generated": "d",
        "made": "d",
    },
    target_under_test = ":sources",
)

# A file that is not under `strip_prefix` fails the analysis.
sphinx_sources(
    name = "not_under_strip_prefix",
    srcs = ["root/index.rst"],
    strip_prefix = "root/extra",
    tags = ["manual"],
)

failure_test(
    name = "not_under_strip_prefix_test",
    message = "sphinx/test/root/index.rst is not under `strip_prefix` (sphinx/test/root/extra)",
    target_under_test = ":not_under_strip_prefix",
)

# A `prefix` that is not a path in the source directory fails the analysis.
sphinx_sources(
    name = "prefix_outside",
    srcs = ["root/index.rst"],
    prefix = "../outside",
    tags = ["manual"],
)

failure_test(
    name = "prefix_outside_test",
    message = "invalid path in the Sphinx source directory: \"../outside/root/index.rst\"",
    target_under_test = ":prefix_outside",
)

# The Sphinx source directory, as a tarball.
sphinx_sources_tar(
    name = "rst",
    srcs = [":sources"],
)

sh_test(
    name = "rst_test",
    size = "small",
    srcs = ["assert_sources.sh"],
    data = [
        ":rst",
        "@bsd_tar_toolchains//:resolved_toolchain",
    ],
    env = {
        "TAR": "$(rootpath @bsd_tar_toolchains//:resolved_toolchain)",
        "TARBALL": "$(rootpath :rst)",
        "TZ": "UTC",
    },
    target_compatible_with = select({
        "@platforms//os:linux": [],
        "@platforms//os:macos": [],
        "//conditions:default": ["@platforms//:incompatible"],
    }),
)

# The script itself: what it takes from the workspace status, and what it rejects.
sh_test(
    name = "build_test",
    size = "small",
    srcs = ["build_test.sh"],
    data = [
        ":fake_sphinx_build",
        "//sphinx:build.sh",
        "@bsd_tar_toolchains//:resolved_toolchain",
    ],
    env = {
        "BUILD": "$(rootpath //sphinx:build.sh)",
        "SPHINX_BUILD": "$(rootpath :fake_sphinx_build)",
        "TAR": "$(rootpath @bsd_tar_toolchains//:resolved_toolchain)",
    },
    target_compatible_with = select({
        "@platforms//os:linux": [],
        "@platforms//os:macos": [],
        "//conditions:default": ["@platforms//:incompatible"],
    }),
)

sh_binary(
    name = "fake_sphinx_build",
    srcs = ["fake_sphinx_build.sh"],
)

string_flag(
    name = "build_sha",
    build_setting_default = "0123456789abcdef",
)

string_flag(
    name = "docs_tag",
    build_setting_default = "v1.2.3",
)

string_flag(
    name = "sphinx_args",
    build_setting_default = "-q  -T",
)

# Stands in for Sphinx, as a (test only) Python library.
py_library(
    name = "fake_sphinx",
    testonly = True,
    srcs = [
        "fake_sphinx/sphinx/__init__.py",
        "fake_sphinx/sphinx/cmd/__init__.py",
        "fake_sphinx/sphinx/cmd/build.py",
    ],
    imports = ["fake_sphinx"],
)

# A dev version, without a sha, with `sphinx-build` made from the Python libraries.
sphinx_html(
    name = "html",
    testonly = True,
    srcs = [":sources"],
    version_file = "VERSION.txt",
    deps = [":fake_sphinx"],
)

# A dev version at a sha, with arguments for `sphinx-build` from the flag.
sphinx_html(
    name = "sha",
    srcs = [":sources"],
    out = "sha.tar",
    build_sha = ":build_sha",
    sphinx_args_flag = ":sphinx_args",
    sphinx_build = ":fake_sphinx_build",
    version = "1.3.1-dev",
)

# A release: tagged, and with an environment for Sphinx.
sphinx_html(
    name = "tagged",
    srcs = [":sources"],
    out = "tagged.tar.zst",
    docs_tag = ":docs_tag",
    env = {"ENVOY_DOCS_LINK_SUFFIX": ""},
    sphinx_args = ["-q"],
    sphinx_build = ":fake_sphinx_build",
    version = "1.2.3",
)

[
    sh_test(
        name = "%s_test" % name,
        size = "small",
        srcs = ["assert_html.sh"],
        data = [
            ":%s" % name,
            ":expected_%s.json" % name,
            "@bsd_tar_toolchains//:resolved_toolchain",
        ],
        env = {
            "EXPECTED_ARGS": " ".join([
                "-W",
                "--keep-going",
                "--color",
                "-j",
                "auto",
                "-b",
                "html",
                "-d",
            ] + sphinx_args),
            "EXPECTED_CONFIG": "$(rootpath :expected_%s.json)" % name,
            "EXPECTED_LINK_SUFFIX": link_suffix,
            "MAGIC": magic,
            "TAR": "$(rootpath @bsd_tar_toolchains//:resolved_toolchain)",
            "TARBALL": "$(rootpath :%s)" % name,
            # The listing shows the mtime (2000-01-01) in the local time zone.
            "TZ": "UTC",
        },
        target_compatible_with = select({
            "@platforms//os:linux": [],
            "@platforms//os:macos": [],
            "//conditions:default": ["@platforms//:incompatible"],
        }),
    )
    for name, magic, sphinx_args, link_suffix in [
        # A gzip tarball by default.
        ("html", "1f8b", [], "UNSET"),
        # An uncompressed one: `ustar` at 257, so only that the first entry is `./`.
        ("sha", "2e2f", ["-q", "-T"], "UNSET"),
        ("tagged", "28b52ffd", ["-q"], ""),
    ]
]
