"""Repository rules for prebuilt V8 wee8 bundles."""

load("//:versions.bzl", "V8_VERSION", "VERSIONS")

WEE8_DEFAULT_STDLIB = "libcxx"
WEE8_STDLIBS = [
    WEE8_DEFAULT_STDLIB,
    "libstdcxx",
]

# V8 build-time defines that the source @v8//:wee8 target propagates to its
# consumers (captured via `bazel aquery` on a V8 CppCompile action). These are
# ABI-affecting and/or gate public V8 headers (e.g. V8_ENABLE_WEBASSEMBLY guards
# src/wasm/c-api.h), so the prebuilt must re-expose them or consumers compiling
# against libwee8.a (e.g. proxy_wasm_cpp_host's v8.cc) get header errors / ABI
# skew. Arch-specific target define is appended per-repo (see _WEE8_ARCH_DEFINE).
_WEE8_COMMON_DEFINES = [
    "GOOGLE3",
    "V8_ADVANCED_BIGINT_ALGORITHMS",
    "V8_CONCURRENT_MARKING",
    "V8_DEPRECATION_WARNINGS",
    "V8_ENABLE_CONTINUATION_PRESERVED_EMBEDDER_DATA",
    "V8_ENABLE_EXTENSIBLE_RO_SNAPSHOT",
    "V8_ENABLE_LAZY_SOURCE_POSITIONS",
    "V8_ENABLE_MAGLEV",
    "V8_ENABLE_SPARKPLUG",
    "V8_ENABLE_TURBOFAN",
    "V8_ENABLE_UNDEFINED_DOUBLE",
    "V8_ENABLE_WEBASSEMBLY",
    "V8_HAVE_TARGET_OS",
    "V8_IMMINENT_DEPRECATION_WARNINGS",
    "V8_TARGET_OS_LINUX",
    "V8_TLS_USED_IN_LIBRARY",
    "V8_TYPED_ARRAY_MAX_SIZE_IN_HEAP=64",
]

# The bundle as downloaded, and the directories its headers are extracted to.
_WEE8_ARCHIVE = "wee8.tar.xz"
_WEE8_HEADERS_DIR = "v8"
_WEE8_WASM_C_API_DIR = "wasm_c_api"

# Canonical label, as it is loaded from the BUILD file of the generated repos.
_WEE8_EXTRACT_BZL = str(Label("//v8:wee8_extract.bzl"))

_WEE8_ARCH_DEFINE = {
    "x86_64": "V8_TARGET_ARCH_X64",
    "aarch64": "V8_TARGET_ARCH_ARM64",
}

# The bundle is not extracted when it is fetched. `:extracted` does that in an
# action, so its inputs are the bundle alone, and when its outputs are cached
# nothing is extracted at all. The headers are directories (tree artifacts).
_WEE8_BUILD = """\
load("@rules_cc//cc:defs.bzl", "cc_library")
load("{extract_bzl}", "wee8_extract")

package(default_visibility = ["//visibility:public"])

exports_files(["{archive}"])

wee8_extract(
    name = "extracted",
    headers_dir = "{headers_dir}",
    tarball = "{archive}",
    wasm_c_api_dir = "{wasm_c_api_dir}",
)

filegroup(
    name = "headers",
    srcs = [":extracted"],
    output_group = "headers",
)

filegroup(
    name = "libs",
    srcs = [":extracted"],
    output_group = "lib",
)

# Not `{wasm_c_api_dir}`: that is the directory itself, an output of `:extracted`.
filegroup(
    name = "wasm_c_api_files",
    srcs = [":extracted"],
    output_group = "wasm_c_api",
)

# The wasm C-API public headers are #included as "wasm-api/wasm.hh", mirroring
# the source @v8//:wee8 target's strip_include_prefix = "third_party". They are
# extracted to their own directory so that this does not put the rest of
# third_party/ on the include path.
cc_library(
    name = "wasm_c_api_headers",
    hdrs = [":wasm_c_api_files"],
    includes = ["{wasm_c_api_dir}"],
)

cc_library(
    name = "wee8",
    srcs = [":libs"],
    hdrs = [":headers"],
    includes = [
        "{headers_dir}",
        "{headers_dir}/include",
    ],
    defines = [
{defines}
    ],
    # System libraries v8_libbase links against (its own `linkopts`). The LLVM
    # toolchain adds these by default so they were never missed under libc++;
    # hermetic gcc on the base glibc 2.31 sysroot links only what is asked for
    # (platform-posix.cc needs dlsym from libdl there).
    linkopts = [
        "-ldl",
        "-lpthread",
        "-lrt",
    ],
    linkstatic = True,
    # abseil/icu are deliberately excluded from libwee8.a (consumers provide
    # their own), so the prebuilt must carry the same abseil LINK deps as the
    # source @v8//:wee8 target or libwee8.a's objects (cpp-heap, turboshaft
    # reducers, ...) are left with undefined absl::container_internal::* refs.
    # Keep in sync with the `deps` of `:noicu/v8` in V8's BUILD.bazel (as
    # patched in envoyproxy/bazel-registry). str_format is additionally needed
    # as a compile dep because proxy-wasm's v8.cc #includes it directly. Also
    # re-expose the wasm C-API headers so the prebuilt is a drop-in.
    deps = [
        ":wasm_c_api_headers",
        "@abseil-cpp//absl/container:btree",
        "@abseil-cpp//absl/container:flat_hash_map",
        "@abseil-cpp//absl/container:flat_hash_set",
        "@abseil-cpp//absl/hash",
        "@abseil-cpp//absl/strings",
        "@abseil-cpp//absl/strings:str_format",
    ],
)
"""

_MISSING_WEE8_BUILD = """\
load("@rules_cc//cc:defs.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

filegroup(
    name = "headers",
    srcs = [],
)

filegroup(
    name = "libs",
    srcs = [],
)

cc_library(
    name = "wee8",
    hdrs = [],
    srcs = [],
    deprecation = "{message}",
    target_compatible_with = ["@platforms//:incompatible"],
)
"""

_WEE8_SOURCE_BUILD = """\
package(default_visibility = ["//visibility:public"])

alias(
    name = "wee8",
    actual = "{actual}",
)
"""

_MISSING_WEE8_SOURCE_MESSAGE = (
    "No wee8 prebuilt for this target platform and no source fallback configured. " +
    "Pass wee8_prebuilt_extension.setup(source = '@v8//:wee8') (or another " +
    "cc_library) in MODULE.bazel to build wee8 from source."
)

def wee8_archive_filename(version, arch, stdlib = WEE8_DEFAULT_STDLIB):
    if stdlib == WEE8_DEFAULT_STDLIB:
        return wee8_legacy_archive_filename(version, arch)
    return "v8-wee8-%s-linux-%s-%s.tar.xz" % (version, arch, stdlib)

def wee8_legacy_archive_filename(version, arch):
    return "v8-wee8-%s-linux-%s.tar.xz" % (version, arch)

def wee8_prebuilt_repo_name(arch, stdlib = WEE8_DEFAULT_STDLIB):
    if stdlib == WEE8_DEFAULT_STDLIB:
        return "wee8_prebuilt_%s" % arch
    return "wee8_prebuilt_%s_libstdcxx" % arch

def wee8_sha256(versions, arch, stdlib = WEE8_DEFAULT_STDLIB):
    arch_entry = versions.get("wee8_sha256", {}).get(arch, "")
    if type(arch_entry) == "dict":
        return arch_entry.get(stdlib, "")
    if stdlib == WEE8_DEFAULT_STDLIB:
        return arch_entry
    return ""

def _resolve_wee8_sha256(arch, stdlib, sha256 = None):
    resolved = sha256 or wee8_sha256(VERSIONS, arch, stdlib)
    if resolved:
        return resolved
    fail(
        "Missing sha256 for published wee8 variant linux-%s (%s) in //:versions.bzl" % (
            arch,
            stdlib,
        ),
    )

def _missing_wee8_message(version, arch, stdlib):
    return (
        "Missing wee8 prebuilt archive for linux-%s (%s). " +
        "Expected release artifact %s in bins-v%s and update //:versions.bzl " +
        "with the matching wee8_sha256 entry."
    ) % (
        arch,
        stdlib,
        wee8_archive_filename(V8_VERSION, arch, stdlib),
        version,
    )

def _wee8_prebuilt_impl(ctx):
    """Implementation for wee8 prebuilt repository rule.

    The bundle is downloaded as an opaque blob, and is extracted by an action
    (see `wee8_extract`).
    """
    sha256 = ctx.attr.sha256
    if sha256:
        ctx.download(
            url = "https://github.com/envoyproxy/toolshed/releases/download/bins-v{version}/{archive}".format(
                version = ctx.attr.version,
                archive = wee8_archive_filename(V8_VERSION, ctx.attr.arch, ctx.attr.stdlib),
            ),
            output = _WEE8_ARCHIVE,
            sha256 = sha256,
        )
    else:
        ctx.file(
            "BUILD.bazel",
            _MISSING_WEE8_BUILD.format(
                message = _missing_wee8_message(
                    ctx.attr.version,
                    ctx.attr.arch,
                    ctx.attr.stdlib,
                ),
            ),
        )
        return

    defines = list(_WEE8_COMMON_DEFINES)
    arch_define = _WEE8_ARCH_DEFINE.get(ctx.attr.arch)
    if arch_define:
        defines.append(arch_define)
    defines_block = "\n".join(['        "%s",' % define for define in defines])
    ctx.file("BUILD.bazel", _WEE8_BUILD.format(
        archive = _WEE8_ARCHIVE,
        defines = defines_block,
        extract_bzl = _WEE8_EXTRACT_BZL,
        headers_dir = _WEE8_HEADERS_DIR,
        wasm_c_api_dir = _WEE8_WASM_C_API_DIR,
    ))
    return ctx.repo_metadata(reproducible = True)

_ARCHES = ["x86_64", "aarch64"]

wee8_prebuilt = repository_rule(
    implementation = _wee8_prebuilt_impl,
    attrs = {
        "version": attr.string(
            mandatory = True,
            doc = "Release version to download",
        ),
        "sha256": attr.string(
            mandatory = True,
            doc = "SHA256 hash of the wee8 archive.",
        ),
        "arch": attr.string(
            mandatory = True,
            values = ["x86_64", "aarch64"],
            doc = "Architecture to target",
        ),
        "stdlib": attr.string(
            default = WEE8_DEFAULT_STDLIB,
            values = WEE8_STDLIBS,
            doc = "C++ standard library ABI variant to target",
        ),
    },
    doc = "Downloads prebuilt wee8 bundles for cross-compilation, to be extracted in an action",
)

def _wee8_source_repo_impl(ctx):
    if ctx.attr.actual:
        ctx.file("BUILD.bazel", _WEE8_SOURCE_BUILD.format(actual = str(ctx.attr.actual)))
    else:
        ctx.file("BUILD.bazel", _MISSING_WEE8_BUILD.format(message = _MISSING_WEE8_SOURCE_MESSAGE))
    return ctx.repo_metadata(reproducible = True)

wee8_source_repo = repository_rule(
    implementation = _wee8_source_repo_impl,
    attrs = {
        "actual": attr.label(
            doc = "Target to alias as :wee8. Unset renders an incompatible stub.",
        ),
    },
    doc = "Aliases a consumer-provided source wee8 target for the //v8:wee8 fallback.",
)

def setup_wee8_prebuilt(
        x86_64_version = None,
        x86_64_sha256 = None,
        x86_64_libstdcxx_version = None,
        x86_64_libstdcxx_sha256 = None,
        aarch64_version = None,
        aarch64_sha256 = None,
        aarch64_libstdcxx_version = None,
        aarch64_libstdcxx_sha256 = None):
    """Setup function shared by module extensions and direct callers.

    Variants with no published archive (an empty sha256 in //:versions.bzl and
    no override) are exposed as an incompatible stub rather than fetched.
    """
    variants = [
        ("x86_64", WEE8_DEFAULT_STDLIB, x86_64_version, x86_64_sha256, True),
        ("x86_64", "libstdcxx", x86_64_libstdcxx_version or x86_64_version, x86_64_libstdcxx_sha256, True),
        ("aarch64", WEE8_DEFAULT_STDLIB, aarch64_version, aarch64_sha256, True),
        ("aarch64", "libstdcxx", aarch64_libstdcxx_version or aarch64_version, aarch64_libstdcxx_sha256, False),
    ]
    for arch, stdlib, version, sha256, required in variants:
        wee8_prebuilt(
            name = wee8_prebuilt_repo_name(arch, stdlib),
            version = version or VERSIONS["bins_release"],
            sha256 = _resolve_wee8_sha256(arch, stdlib, sha256) if required else (sha256 or wee8_sha256(VERSIONS, arch, stdlib)),
            arch = arch,
            stdlib = stdlib,
        )
