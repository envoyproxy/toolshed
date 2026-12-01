load("@bazel_skylib//rules:write_file.bzl", "write_file")
load("@rules_pkg//pkg:pkg.bzl", "pkg_tar")
load("@rules_shell//shell:sh_test.bzl", "sh_test")
load("//v8:wee8_extract.bzl", "wee8_extract")

licenses(["notice"])

# A synthetic wee8 bundle, with the layout of a released one, to check what
# `wee8_extract` keeps of it. The content of each file is its path in the bundle.

_LIB = "lib/libwee8.a"

# Everything in include/, and the headers in third_party/ and src/.
_HEADERS = [
    "include/cppgc/internal/gc-info.h",
    "include/v8-version.h",
    "include/v8config.inc",
    "src/wasm/c-api.h",
    "third_party/other/other.h",
    "third_party/wasm-api/wasm.h",
    "third_party/wasm-api/wasm.hh",
]

# Extracted again on their own, without `third_party/`.
_WASM_C_API = [
    "wasm-api/wasm.h",
    "wasm-api/wasm.hh",
]

_DROPPED = [
    "_virtual_includes/wee8/wasm-api/wasm.h",
    "lib/other.a",
    "noicu/torque-generated/bit-fields.h",
    "src/builtins/builtins.inc",
    "src/wasm/c-api.cc",
    "third_party/other/other.cc",
    "third_party/wasm-api/README.md",
]

_BUNDLE = [_LIB] + _HEADERS + _DROPPED

_LINUX = ["@platforms//os:linux"]

[
    write_file(
        name = "bundle_file_%d" % i,
        out = "fixture/" + path,
        content = [path],
        target_compatible_with = _LINUX,
    )
    for i, path in enumerate(_BUNDLE)
]

pkg_tar(
    name = "bundle",
    extension = "tar.xz",
    files = {":fixture/" + path: path for path in _BUNDLE},
    owner = "0.0",
    ownername = ".",
    portable_mtime = True,
    stamp = 0,
    target_compatible_with = _LINUX,
)

wee8_extract(
    name = "extracted",
    headers_dir = "v8",
    tarball = ":bundle",
    target_compatible_with = _LINUX,
    wasm_c_api_dir = "wasm_c_api",
)

filegroup(
    name = "extracted_headers",
    srcs = [":extracted"],
    output_group = "headers",
    target_compatible_with = _LINUX,
)

filegroup(
    name = "extracted_lib",
    srcs = [":extracted"],
    output_group = "lib",
    target_compatible_with = _LINUX,
)

filegroup(
    name = "extracted_wasm_c_api",
    srcs = [":extracted"],
    output_group = "wasm_c_api",
    target_compatible_with = _LINUX,
)

sh_test(
    name = "wee8_extract_test",
    size = "small",
    srcs = ["wee8_extract_test.sh"],
    data = [
        ":extracted_headers",
        ":extracted_lib",
        ":extracted_wasm_c_api",
    ],
    env = {
        "EXPECTED_HEADERS": " ".join(_HEADERS),
        "EXPECTED_LIB": _LIB,
        "EXPECTED_WASM_C_API": " ".join(_WASM_C_API),
        "HEADERS": "$(rootpath :extracted_headers)",
        "LIB": "$(rootpath :extracted_lib)",
        "WASM_C_API": "$(rootpath :extracted_wasm_c_api)",
    },
    target_compatible_with = _LINUX,
)
