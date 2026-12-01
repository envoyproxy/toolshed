"""Rule to extract a prebuilt V8 wee8 bundle in an action."""

_TAR_TOOLCHAIN_TYPE = "@aspect_bazel_lib//lib:tar_toolchain_type"

# argv[1]  bsdtar executable (from the resolved tar toolchain)
# argv[2]  wee8 bundle (tar.xz)
# argv[3]  output libwee8.a path
# argv[4]  output directory for the headers
# argv[5]  output directory for the wasm C-API headers
#
# The headers are limited to the ones that were exposed when the bundle was
# extracted by the repository rule: everything in include/, and the headers in
# third_party/ and src/. libarchive's `*` matches across `/`.
#
# The wasm C-API headers are also extracted on their own, so that they can be put
# on the include path as `wasm-api/` without the rest of third_party/.
_EXTRACT_SCRIPT = r"""
set -euo pipefail

BSDTAR="$1"
TARBALL="$2"
LIB="$3"
HEADERS="$4"
WASM_C_API="$5"

"$BSDTAR" -xOf "$TARBALL" lib/libwee8.a > "$LIB"
if [ ! -s "$LIB" ]; then
    echo "ERROR: lib/libwee8.a missing from $TARBALL" >&2
    exit 1
fi
"$BSDTAR" -xf "$TARBALL" -C "$HEADERS" \
    --include 'include/*' \
    --include 'third_party/*.h' \
    --include 'third_party/*.hh' \
    --include 'src/*.h'
"$BSDTAR" -xf "$TARBALL" -C "$WASM_C_API" --strip-components 1 \
    --include 'third_party/wasm-api/*.h' \
    --include 'third_party/wasm-api/*.hh'
"""

def _wee8_extract_impl(ctx):
    """Extracts the library and headers from a wee8 bundle.

    The input is a single tarball blob, so the action key is computable without
    extracting anything, and nothing is extracted when the outputs are cached.
    """
    bsdtar = ctx.toolchains[_TAR_TOOLCHAIN_TYPE]
    tarball = ctx.file.tarball
    lib = ctx.actions.declare_file("lib/libwee8.a")
    headers = ctx.actions.declare_directory(ctx.attr.headers_dir)
    wasm_c_api = ctx.actions.declare_directory(ctx.attr.wasm_c_api_dir)

    ctx.actions.run_shell(
        inputs = [tarball],
        tools = [bsdtar.tarinfo.binary],
        outputs = [lib, headers, wasm_c_api],
        env = bsdtar.tarinfo.default_env,
        command = _EXTRACT_SCRIPT,
        arguments = [
            bsdtar.tarinfo.binary.path,
            tarball.path,
            lib.path,
            headers.path,
            wasm_c_api.path,
        ],
        mnemonic = "Wee8Extract",
        progress_message = "Extracting wee8 prebuilt %{label}",
    )

    return [
        DefaultInfo(files = depset([lib, headers, wasm_c_api])),
        OutputGroupInfo(
            headers = depset([headers]),
            lib = depset([lib]),
            wasm_c_api = depset([wasm_c_api]),
        ),
    ]

wee8_extract = rule(
    implementation = _wee8_extract_impl,
    attrs = {
        "headers_dir": attr.string(
            mandatory = True,
            doc = "Directory to extract the headers to.",
        ),
        "tarball": attr.label(
            mandatory = True,
            allow_single_file = True,
            doc = "The wee8 bundle, as downloaded.",
        ),
        "wasm_c_api_dir": attr.string(
            mandatory = True,
            doc = "Directory to extract the wasm C-API headers to (as `wasm-api/`).",
        ),
    },
    toolchains = [_TAR_TOOLCHAIN_TYPE],
    doc = """Extracts `lib/libwee8.a` and the headers from a wee8 bundle.

The library is the `lib` output group, the headers a directory in the `headers`
output group, and the wasm C-API headers a directory in the `wasm_c_api` group.
""",
)
