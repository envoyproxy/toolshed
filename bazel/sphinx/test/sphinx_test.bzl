"""Tests for `sphinx_sources` and `sphinx_html`."""

load("@bazel_skylib//lib:unittest.bzl", "analysistest", "asserts")
load("//sphinx:sphinx.bzl", "SphinxSourcesInfo")

def _tree_impl(ctx):
    tree = ctx.actions.declare_directory(ctx.label.name)
    ctx.actions.run_shell(
        outputs = [tree],
        command = """
mkdir -p "$1/sub"
echo top > "$1/top.rst"
echo gen > "$1/sub/gen.rst"
""",
        arguments = [tree.path],
    )
    return [DefaultInfo(files = depset([tree]))]

tree = rule(
    implementation = _tree_impl,
    doc = "A directory (tree artifact) of generated docs.",
)

def _source_paths_test_impl(ctx):
    env = analysistest.begin(ctx)
    info = analysistest.target_under_test(env)[SphinxSourcesInfo]
    sources = {
        source.path: source.file.short_path
        for source in info.sources.to_list()
    }
    kinds = {
        source.path: source.kind
        for source in info.sources.to_list()
        if source.kind != "f"
    }
    asserts.equals(env, ctx.attr.expected_kinds, kinds)
    asserts.equals(env, ctx.attr.expected, sources)
    asserts.equals(
        env,
        sorted({path: True for path in sources.values()}),
        sorted([file.short_path for file in info.files.to_list()]),
    )
    return analysistest.end(env)

source_paths_test = analysistest.make(
    _source_paths_test_impl,
    attrs = {
        "expected": attr.string_dict(
            doc = "The path in the Sphinx source directory of each source (by its short path).",
        ),
        "expected_kinds": attr.string_dict(
            doc = "The kind of each source that is not a file, by its path.",
        ),
    },
)

def _failure_test_impl(ctx):
    env = analysistest.begin(ctx)
    asserts.expect_failure(env, ctx.attr.message)
    return analysistest.end(env)

failure_test = analysistest.make(
    _failure_test_impl,
    attrs = {
        "message": attr.string(mandatory = True),
    },
    expect_failure = True,
)
