load("@rules_python//python:defs.bzl", "py_test")
load("@rules_python//python:pip.bzl", "compile_pip_requirements")
load("@rules_shell//shell:sh_test.bzl", "sh_test")
load("@sphinx_test_pip3//:requirements.bzl", "requirement")
load("//sphinx:sphinx.bzl", "sphinx_html", "sphinx_sources")

compile_pip_requirements(
    name = "requirements",
    src = "requirements.in",
    extra_args = [
        "--allow-unsafe",
        "--generate-hashes",
    ],
    python_version = "3.12",
    requirements_txt = "requirements.txt",
    tags = ["requires-network"],
)

ROOT = [
    "root/conf.py",
    "root/config.yaml",
    "root/index.rst",
]

py_test(
    name = "resolve_test",
    size = "small",
    srcs = ["resolve_test.py"],
    data = ["root/config.yaml"],
    deps = [
        "//sphinx/ext:yaml_include",
        requirement("pyyaml"),
    ],
)

# Builds the docs in `root` with Sphinx, and docs that should fail.
py_test(
    name = "directive_test",
    size = "medium",
    srcs = ["directive_test.py"],
    data = ROOT,
    deps = [
        "//sphinx/ext:yaml_include",
        requirement("pyyaml"),
        requirement("sphinx"),
    ],
)

sphinx_sources(
    name = "root",
    srcs = ROOT,
    strip_prefix = "root",
)

# The same docs built with `sphinx_html`: with the extension, and Sphinx itself, as `deps`.
sphinx_html(
    name = "html",
    testonly = True,
    srcs = [":root"],
    version = "1.2.3-dev",
    deps = [
        "//sphinx/ext:yaml_include",
        requirement("pyyaml"),
        requirement("sphinx"),
    ],
)

sh_test(
    name = "html_test",
    size = "small",
    srcs = ["assert_html.sh"],
    data = [
        ":html",
        "@bsd_tar_toolchains//:resolved_toolchain",
    ],
    env = {
        "TAR": "$(rootpath @bsd_tar_toolchains//:resolved_toolchain)",
        "TARBALL": "$(rootpath :html)",
    },
    target_compatible_with = select({
        "@platforms//os:linux": [],
        "@platforms//os:macos": [],
        "//conditions:default": ["@platforms//:incompatible"],
    }),
)
