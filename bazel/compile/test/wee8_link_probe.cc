// Links the wee8 prebuilt through the wasm C++ API, which is what Envoy's
// proxy-wasm v8 runtime uses (wasm::Engine::make / wasm::Store::make).
//
// The wasm *C* API (wasm_engine_new & co.) is intentionally compiled out of
// src/wasm/c-api.cc by the v8 patch in envoyproxy/bazel-registry (`#if 0`
// around the extern "C" block), so it must not be probed here.
#include "wasm-api/wasm.hh"

// The headers of V8 itself, by way of each of the include roots of the prebuilt
// (the bundle, and its include/), as proxy-wasm's v8 runtime includes them.
#include "include/v8-version.h"
#include "v8-version.h"

static_assert(V8_MAJOR_VERSION > 0, "the V8 headers of the prebuilt are not usable");

int main() {
  auto engine = wasm::Engine::make();
  auto store = wasm::Store::make(engine.get());
  return store ? 0 : 1;
}
