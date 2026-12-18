A made-up checkout for the site's preview: `crusti-deps bazel --checkout plugins/deps/example`
writes the modules the preview shows. The mobile module pins an older abseil-cpp, and the root
module overrides grpc, so both are shown as pins that disagree.
