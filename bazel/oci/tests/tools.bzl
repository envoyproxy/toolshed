"""The tools of `oci_base_edit` (from the toolchains), to run its script in a test."""

_TOOLCHAINS = {
    "jq": "@aspect_bazel_lib//lib:jq_toolchain_type",
    "tar": "@aspect_bazel_lib//lib:tar_toolchain_type",
}

def _toolchain_tool_impl(ctx):
    if ctx.attr.tool == "jq":
        tool = ctx.toolchains[_TOOLCHAINS["jq"]].jqinfo.bin
        files = depset()
    else:
        toolchain = ctx.toolchains[_TOOLCHAINS["tar"]]
        tool = toolchain.tarinfo.binary
        files = toolchain.default.files
    return [DefaultInfo(
        files = depset([tool]),
        runfiles = ctx.runfiles(transitive_files = files),
    )]

toolchain_tool = rule(
    implementation = _toolchain_tool_impl,
    attrs = {
        "tool": attr.string(
            mandatory = True,
            values = _TOOLCHAINS.keys(),
        ),
    },
    toolchains = _TOOLCHAINS.values(),
)
