"""Sphinx docs, built from sources in the build graph in a single action.

`sphinx_sources` places files (and the contents of directories, ie tree artifacts, and of
tarballs) at paths in a Sphinx source directory. Nothing is copied or archived to do so: the
paths are carried in a provider (`SphinxSourcesInfo`), which other rules can return too, eg for
docs that they generate. `sphinx_generated_sources` is one: a directory written by a tool.

`sphinx_html` takes the sources, and in one action: populates the source directory, derives the
Envoy docs build config, runs `sphinx-build`, and writes the generated docs to a reproducible
tarball. The archive is the only one there is: nothing is compressed or unpacked on the way.

```starlark
load("@envoy_toolshed//sphinx:sphinx.bzl", "sphinx_html", "sphinx_sources")

sphinx_sources(
    name = "conf",
    srcs = ["conf.py"],
)

sphinx_sources(
    name = "root",
    srcs = glob(["root/**/*.rst"]),
    strip_prefix = "root",
)

sphinx_sources(
    name = "version_history",
    srcs = [":version_histories"],  # a tree artifact
    prefix = "version_history",
    strip_prefix = "version_histories",
)

sphinx_html(
    name = "html",
    srcs = [
        ":conf",
        ":root",
        ":version_history",
    ],
    out = "html.tar.gz",
    version_file = "//:VERSION.txt",
    deps = [
        requirement("sphinx"),
        requirement("sphinx-rtd-theme"),
    ],
)
```

`deps` are the Python libraries that the docs are built with: Sphinx, and the theme and the
extensions that `conf.py` uses. `sphinx_build_binary` makes the same `sphinx-build` on its own,
for `sphinx_html`s to share (`sphinx_build`).

The build config is the one that `envoy.docs.sphinx_runner` provides, and is provided the same
way: as a YAML (JSON) file, at the path in the `ENVOY_DOCS_BUILD_CONFIG` environment variable.
The configs in the docs are not validated (`skip_validation`), which the runner has a validator
and the descriptors of the protos for.

`sphinx_sources_tar` is a tarball of the source directory, for anything else that wants the rst:
the docs build does not use it.

`//sphinx/ext:yaml_include` is a Sphinx extension, for `deps` (with PyYAML) and the `extensions`
of `conf.py`. Its `yamlinclude` directive is a `literalinclude` that can include a node of a
YAML file by its path (`:path: static_resources.listeners[name=listener_0]`), so that what is
included follows the node as the file changes, and the build fails if the node is no longer
there.
"""

load("@bazel_skylib//rules:common_settings.bzl", "BuildSettingInfo")
load("@rules_python//python:defs.bzl", "py_binary")
load("//tarball:compressed_tar.bzl", "COMPRESSORS")

_SPHINX_BUILD_MAIN = Label("//sphinx:sphinx_build.py")

_TAR_TOOLCHAIN_TYPE = "@aspect_bazel_lib//lib:tar_toolchain_type"

# Compression of the docs tarball, by its extension.
_COMPRESSION = {
    ".tar": None,
    ".tar.gz": "gzip",
    ".tar.zst": "zstd",
}

SphinxSourcesInfo = provider(
    doc = "Sources for Sphinx, and their paths in the Sphinx source directory.",
    fields = {
        "files": "depset of the Files in `sources`.",
        "sources": """depset of `struct(kind, path, file)`: `path` is the path in the Sphinx
source directory, and `file` the File to put there (`kind` is `f`). For a directory (tree
artifact, `d`) or a tarball (`t`) its contents are put in the directory at the path, which can
then be empty (the root).""",
    },
)

def _check_path(path):
    """Fail for a path that is not one in the Sphinx source directory."""
    if not path:
        return
    if "\t" in path or "\n" in path:
        fail("sphinx sources: path with a tab or a newline: %r" % path)
    for part in path.split("/"):
        if part in ["", ".", ".."]:
            fail("sphinx sources: invalid path in the Sphinx source directory: %r" % path)

def sphinx_sources_info(sources = {}, archives = [], transitive = []):
    """Create a `SphinxSourcesInfo`.

    Args:
        sources: Mapping of a path in the Sphinx source directory to the File to put there, or
            for a directory (tree artifact) to put the contents of there.
        archives: `(path, File)`s of tarballs to put the contents of at the path.
        transitive: `SphinxSourcesInfo`s to include.

    Returns:
        The `SphinxSourcesInfo`.
    """
    for path in sources.keys() + [path for path, _ in archives]:
        _check_path(path)
    return SphinxSourcesInfo(
        files = depset(
            sources.values() + [file for _, file in archives],
            transitive = [info.files for info in transitive],
        ),
        sources = depset(
            [
                struct(file = file, kind = "d" if file.is_directory else "f", path = path)
                for path, file in sources.items()
            ] + [
                struct(file = file, kind = "t", path = path)
                for path, file in archives
            ],
            transitive = [info.sources for info in transitive],
        ),
    )

def _repo_path(file):
    """The path of a file from the root of its repo."""
    path = file.short_path
    if path.startswith("../"):
        return path.split("/", 2)[2]
    return path

def _source_path(ctx, file):
    """The path of a file in the Sphinx source directory."""
    strip_prefix = ctx.attr.strip_prefix
    if strip_prefix.startswith("/"):
        strip_prefix = strip_prefix.strip("/")
    else:
        strip_prefix = "/".join([part for part in [file.owner.package, strip_prefix.strip("/")] if part])

    path = _repo_path(file)
    if not strip_prefix:
        pass
    elif path == strip_prefix:
        path = ""
    elif path.startswith(strip_prefix + "/"):
        path = path[len(strip_prefix) + 1:]
    else:
        fail("sphinx_sources: %s is not under `strip_prefix` (%s)" % (path, strip_prefix))

    path = "/".join([part for part in [ctx.attr.prefix.strip("/"), path] if part])
    if not path and not file.is_directory:
        fail("sphinx_sources: %s has no path left after `strip_prefix`" % file.short_path)
    return path

def _sphinx_sources_impl(ctx):
    sources = {}
    for file in ctx.files.srcs:
        path = _source_path(ctx, file)
        if path in sources:
            fail("sphinx_sources: %s is provided twice (%s, %s)" % (path, sources[path].short_path, file.short_path))
        sources[path] = file
    info = sphinx_sources_info(
        sources = sources,
        archives = [(ctx.attr.prefix.strip("/"), file) for file in ctx.files.archives],
        transitive = [dep[SphinxSourcesInfo] for dep in ctx.attr.deps],
    )
    return [
        DefaultInfo(files = info.files),
        info,
    ]

sphinx_sources = rule(
    implementation = _sphinx_sources_impl,
    doc = """Sources for Sphinx, at paths in the Sphinx source directory.

By default a file's path is its path from its package, so `root/intro/index.rst` in the package
of the target is at `root/intro/index.rst`. `strip_prefix` removes leading directories from that,
and `prefix` adds them.

A directory (tree artifact) in `srcs` provides its contents, in a directory at its path: to
provide the contents of `:generated` in `api`, set `strip_prefix = "generated"` and
`prefix = "api"`.

The contents of the tarballs in `archives` are provided in `prefix`. A tarball can only have
files and directories: one with a symlink fails the build (`tar -h` archives what a symlink is
to, eg for the inputs of a `genrule`, which are symlinks). Symlinks in a directory are followed.
""",
    attrs = {
        "archives": attr.label_list(
            allow_files = True,
            doc = "Tarballs, the contents of which are put in `prefix`.",
        ),
        "deps": attr.label_list(
            doc = "Other sources to include, as they are: `prefix` and `strip_prefix` do not apply to them.",
            providers = [SphinxSourcesInfo],
        ),
        "prefix": attr.string(
            doc = "Directory in the Sphinx source directory to put `srcs` in.",
        ),
        "srcs": attr.label_list(
            allow_files = True,
            doc = "Files, and directories (tree artifacts).",
        ),
        "strip_prefix": attr.string(
            doc = """Leading directories to remove from the paths of `srcs`: relative to the
package of each file, or from the root of its repo when it starts with `/`. It is an error for
a file not to be under it.""",
        ),
    },
)

def _sphinx_generated_sources_impl(ctx):
    out = ctx.actions.declare_directory(ctx.label.name)
    args = ctx.actions.args()
    for arg in ctx.attr.args:
        args.add(ctx.expand_location(arg, targets = ctx.attr.srcs))
    args.add(out.path)
    ctx.actions.run(
        executable = ctx.executable.tool,
        arguments = [args],
        inputs = ctx.files.srcs,
        outputs = [out],
        mnemonic = "SphinxGeneratedSources",
        progress_message = "Generating Sphinx sources %{label}",
        use_default_shell_env = True,
    )
    info = sphinx_sources_info(sources = {ctx.attr.prefix.strip("/"): out})
    return [
        DefaultInfo(files = info.files),
        info,
    ]

sphinx_generated_sources = rule(
    implementation = _sphinx_generated_sources_impl,
    doc = """Sources for Sphinx that a tool generates.

The tool is given a directory to write to as its last argument, and what it writes there is
provided in `prefix` (by default the root of the Sphinx source directory).
""",
    attrs = {
        "args": attr.string_list(
            doc = "Arguments for the tool, with any `$(location)` of `srcs` expanded.",
        ),
        "prefix": attr.string(
            doc = "Directory in the Sphinx source directory to put what is generated in.",
        ),
        "srcs": attr.label_list(
            allow_files = True,
            doc = "Inputs for the tool.",
        ),
        "tool": attr.label(
            cfg = "exec",
            doc = "Executable that writes sources to the directory that is its last argument.",
            executable = True,
            mandatory = True,
        ),
    },
)

def _manifest_line(source):
    # The root is `.`: the lines are read with a whitespace separator, which skips empty fields.
    return "%s\t%s\t%s" % (source.kind, source.path or ".", source.file.path)

def _write_manifest(ctx, info):
    manifest = ctx.actions.declare_file(ctx.label.name + ".sources")
    args = ctx.actions.args()
    args.set_param_file_format("multiline")
    args.add_all(info.sources, map_each = _manifest_line)
    ctx.actions.write(manifest, args)
    return manifest

def _add_tar_args(ctx, args, tools):
    """Add the arguments for the tarball, and return the tar toolchain."""
    tar = ctx.toolchains[_TAR_TOOLCHAIN_TYPE]
    args.add(ctx.outputs.out, format = "--out=%s")
    args.add(tar.tarinfo.binary, format = "--tar=%s")
    if ctx.executable.compressor:
        tools.append(ctx.attr.compressor[DefaultInfo].files_to_run)
        args.add(ctx.executable.compressor, format = "--compressor=%s")
        args.add_all(ctx.attr.compressor_args, format_each = "--compressor-arg=%s")
    return tar

def _compressor_kwargs(rule_name, out, kwargs):
    """The compressor attributes for a tarball, by its extension."""
    for attr in ["compressor", "compressor_args"]:
        if attr in kwargs:
            fail("%s: `%s` is set from the extension of `out`" % (rule_name, attr))
    extensions = [extension for extension in _COMPRESSION if out.endswith(extension)]
    if not extensions:
        fail("%s: `out` must end with one of %s, got %r" % (rule_name, sorted(_COMPRESSION), out))
    compression = _COMPRESSION[extensions[0]]
    if not compression:
        return {}
    compressor = COMPRESSORS[compression]
    return {
        "compressor": compressor.compressor,
        "compressor_args": compressor.args,
    }

_TAR_ATTRS = {
    "compressor": attr.label(
        cfg = "exec",
        doc = "Executable compressing stdin to stdout, for the tarball.",
        executable = True,
    ),
    "compressor_args": attr.string_list(
        doc = "Arguments for the compressor.",
    ),
    "out": attr.output(
        doc = "The tarball.",
        mandatory = True,
    ),
    "srcs": attr.label_list(
        doc = "The sources, eg `sphinx_sources`.",
        mandatory = True,
        providers = [SphinxSourcesInfo],
    ),
    "_build": attr.label(
        allow_single_file = True,
        cfg = "exec",
        default = Label("//sphinx:build.sh"),
    ),
}

def _sphinx_sources_tar_impl(ctx):
    info = sphinx_sources_info(transitive = [src[SphinxSourcesInfo] for src in ctx.attr.srcs])
    manifest = _write_manifest(ctx, info)
    tools = []
    args = ctx.actions.args()
    args.add("--sources-only")
    args.add(manifest, format = "--manifest=%s")
    tar = _add_tar_args(ctx, args, tools)
    ctx.actions.run(
        executable = ctx.file._build,
        arguments = [args],
        inputs = depset([ctx.file._build, manifest], transitive = [info.files, tar.default.files]),
        tools = tools,
        outputs = [ctx.outputs.out],
        env = tar.tarinfo.default_env,
        mnemonic = "SphinxSourcesTar",
        progress_message = "Writing Sphinx sources %{output}",
        toolchain = _TAR_TOOLCHAIN_TYPE,
        use_default_shell_env = True,
    )
    return [DefaultInfo(files = depset([ctx.outputs.out]))]

sphinx_sources_tar_rule = rule(
    implementation = _sphinx_sources_tar_impl,
    doc = "A tarball of the Sphinx source directory (see `sphinx_sources_tar`).",
    attrs = _TAR_ATTRS,
    toolchains = [_TAR_TOOLCHAIN_TYPE],
)

def sphinx_sources_tar(name, srcs, out = None, **kwargs):
    """A tarball of the Sphinx source directory, as `sphinx_html` populates it.

    The tarball is reproducible, as that of `sphinx_html` is.

    Args:
        name: Target name.
        srcs: `sphinx_sources` (or anything providing `SphinxSourcesInfo`).
        out: The tarball: `.tar`, `.tar.gz` (pigz) or `.tar.zst` (zstd). `<name>.tar.gz` by
            default.
        **kwargs: Common attributes, eg `tags`, `visibility`.
    """
    out = out or name + ".tar.gz"
    kwargs.update(_compressor_kwargs("sphinx_sources_tar", out, kwargs))
    sphinx_sources_tar_rule(
        name = name,
        srcs = srcs,
        out = out,
        **kwargs
    )

def sphinx_build_binary(name, deps, **kwargs):
    """`sphinx-build`, with the Python libraries that the docs are built with.

    Args:
        name: Target name.
        deps: Sphinx, and the theme and the extensions that `conf.py` uses.
        **kwargs: Further attributes of `py_binary`.
    """

    # The main is in a `sphinx` directory, which an `__init__.py` would make a `sphinx` package
    # that could be imported in place of Sphinx.
    kwargs.setdefault("legacy_create_init", False)
    py_binary(
        name = name,
        srcs = [_SPHINX_BUILD_MAIN],
        main = _SPHINX_BUILD_MAIN,
        deps = deps,
        **kwargs
    )

def _flag(target):
    return target[BuildSettingInfo].value if target else ""

def _sphinx_html_impl(ctx):
    out = ctx.outputs.out
    info = sphinx_sources_info(transitive = [src[SphinxSourcesInfo] for src in ctx.attr.srcs])

    if not ctx.attr.version and not ctx.file.version_file:
        fail("sphinx_html: one of `version` or `version_file` must be set")

    manifest = _write_manifest(ctx, info)
    inputs = [ctx.file._build, manifest]
    tools = [ctx.attr.sphinx_build[DefaultInfo].files_to_run]

    args = ctx.actions.args()
    args.add(ctx.executable.sphinx_build, format = "--sphinx-build=%s")
    args.add(manifest, format = "--manifest=%s")
    tar = _add_tar_args(ctx, args, tools)
    args.add(ctx.attr.builder, format = "--builder=%s")
    args.add(ctx.attr.jobs, format = "--jobs=%s")
    args.add(ctx.attr.docs_base_url, format = "--docs-base-url=%s")
    if ctx.attr.version:
        args.add(ctx.attr.version, format = "--version=%s")
    else:
        inputs.append(ctx.file.version_file)
        args.add(ctx.file.version_file, format = "--version-file=%s")
    if ctx.attr.stamp:
        # The sha and the tag can come from the workspace status: `BUILD_DOCS_SHA`,
        # `ENVOY_BUILD_SCM_REVISION` or `BUILD_SCM_REVISION`, and `BUILD_DOCS_TAG`, each with the
        # `STABLE_` prefix (the stable status, `info_file`) or without (the volatile one).
        inputs.extend([ctx.info_file, ctx.version_file])
        args.add("--stamp")
        args.add_all([ctx.info_file, ctx.version_file], format_each = "--status-file=%s")
    build_sha = _flag(ctx.attr.build_sha)
    if build_sha:
        args.add(build_sha, format = "--build-sha=%s")
    docs_tag = _flag(ctx.attr.docs_tag)
    if docs_tag:
        args.add(docs_tag, format = "--docs-tag=%s")
    args.add("--")
    args.add_all(ctx.attr.sphinx_args)
    args.add_all([arg for arg in _flag(ctx.attr.sphinx_args_flag).replace("\t", " ").replace("\n", " ").split(" ") if arg])

    ctx.actions.run(
        executable = ctx.file._build,
        arguments = [args],
        inputs = depset(inputs, transitive = [info.files, tar.default.files]),
        tools = tools,
        outputs = [out],
        env = dict(tar.tarinfo.default_env, **ctx.attr.env),
        mnemonic = "SphinxHtml",
        progress_message = "Building Sphinx docs %{output}",
        toolchain = _TAR_TOOLCHAIN_TYPE,
        use_default_shell_env = True,
    )
    return [DefaultInfo(files = depset([out]))]

sphinx_html_rule = rule(
    implementation = _sphinx_html_impl,
    doc = "A tarball of Sphinx docs, built from `sphinx_sources` (see `sphinx_html`).",
    attrs = dict(_TAR_ATTRS, **{
        "build_sha": attr.label(
            doc = "String build setting with the sha that the docs are built from.",
            providers = [BuildSettingInfo],
        ),
        "builder": attr.string(
            default = "html",
            doc = "The Sphinx builder (`sphinx-build -b`).",
        ),
        "docs_base_url": attr.string(
            default = "https://www.envoyproxy.io/docs/envoy",
            doc = "Where the docs of the versions in the sources' `versions.yaml` are published.",
        ),
        "docs_tag": attr.label(
            doc = "String build setting with the tag that the docs are built for.",
            providers = [BuildSettingInfo],
        ),
        "env": attr.string_dict(
            doc = "Environment variables for Sphinx, ie for `conf.py` and the extensions.",
        ),
        "jobs": attr.string(
            default = "auto",
            doc = "The number of processes that Sphinx builds with (`sphinx-build -j`).",
        ),
        "sphinx_args": attr.string_list(
            doc = "Further arguments for `sphinx-build`.",
        ),
        "sphinx_args_flag": attr.label(
            doc = "String build setting with further (whitespace separated) arguments for `sphinx-build`.",
            providers = [BuildSettingInfo],
        ),
        "sphinx_build": attr.label(
            cfg = "exec",
            doc = "Executable with the command line of `sphinx-build`.",
            executable = True,
            mandatory = True,
        ),
        "stamp": attr.int(
            default = 0,
            doc = "Whether the sha and the tag can come from the workspace status (1) or not (0).",
            values = [0, 1],
        ),
        "version": attr.string(
            doc = "The version of the docs, eg `1.41.0-dev`.",
        ),
        "version_file": attr.label(
            allow_single_file = True,
            doc = "File containing the version of the docs, when `version` is not set.",
        ),
    }),
    toolchains = [_TAR_TOOLCHAIN_TYPE],
)

def sphinx_html(name, srcs, deps = None, sphinx_build = None, out = None, **kwargs):
    """A tarball of Sphinx docs, built from `sphinx_sources` in a single action.

    The version of the docs (`version`, or the contents of `version_file`), the sha and the tag
    decide the build config, as `envoy.docs.sphinx_runner` does:

    - without a tag, a version that is not a `-dev` one is its own tag (`v<version>`)
    - with a tag the docs are a release (`tagged`): the tag must be the version, and the
      sources must have its version history (`version_history/v<minor>/v<version>.rst`)
    - without one they are a `pre-release`, at the sha (`UNKNOWN` when there is none), the first
      6 characters of which are in the version of the docs

    The sha and tag come from the `build_sha` and `docs_tag` build settings, and for a stamped
    build (`stamp = 1`) otherwise from the workspace status, or else from the environment
    (`BUILD_DOCS_SHA`, `ENVOY_BUILD_SCM_REVISION` or `BUILD_SCM_REVISION`, and `BUILD_DOCS_TAG`).

    As with any stamped action, the docs are only rebuilt for a change to the stable status, ie
    to the keys that have the `STABLE_` prefix (`STABLE_BUILD_DOCS_SHA` etc, which are preferred):
    a change to the others alone leaves docs that are already built at the old sha or tag. Keep
    the sha out of builds that do not need it: the docs are rebuilt whenever it changes.

    The tarball is reproducible for the same docs: entries are sorted, owned by root, and have
    `pkg_tar`'s mtime (2000-01-01). Whether the docs are the same is up to Sphinx and `conf.py`,
    eg a date in them: `SOURCE_DATE_EPOCH` can be set in `env`.

    Args:
        name: Target name.
        srcs: `sphinx_sources` (or anything providing `SphinxSourcesInfo`).
        deps: The Python libraries that the docs are built with: Sphinx, and the theme and the
            extensions that `conf.py` uses.
        sphinx_build: Instead of `deps`, an executable with the command line of
            `sphinx-build`, eg a `sphinx_build_binary`.
        out: The tarball: `.tar`, `.tar.gz` (pigz) or `.tar.zst` (zstd). `<name>.tar.gz` by
            default.
        **kwargs: Further attributes of `sphinx_html_rule`, and common attributes, eg
            `exec_properties`, `tags`, `visibility`.
    """
    if (deps == None) == (sphinx_build == None):
        fail("sphinx_html: one of `deps` or `sphinx_build` must be set")
    if not sphinx_build:
        sphinx_build = name + ".sphinx_build"
        sphinx_build_binary(
            name = sphinx_build,
            deps = deps,
            tags = ["manual"],
            testonly = kwargs.get("testonly"),
            visibility = ["//visibility:private"],
        )
    out = out or name + ".tar.gz"
    kwargs.update(_compressor_kwargs("sphinx_html", out, kwargs))
    sphinx_html_rule(
        name = name,
        srcs = srcs,
        out = out,
        sphinx_build = sphinx_build,
        **kwargs
    )
