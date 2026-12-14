#!/usr/bin/env bash

# Builds the plugins that are built on their own, and puts each in a directory as
# plugin-<name>-<hash>.wasm, where <hash> is of its contents. If the site's page is in the
# directory, the script writes two lists into it from the plugins' manifests: the plugins to
# load, ordered so each comes after the plugins it needs or wants, and the plugin data to
# fetch while the page loads. `assemble.js` reads the manifests, and needs node.
# Trunk runs this after it builds the site.
#
# A plugin's file is named for its contents, as the site's own files are, so that a page
# never loads a plugin from another build of the site.

set -euo pipefail

OUT="${1:?Usage: plugins.sh <directory>}"
# Each plugin, and the package that builds it if that is not crusti-<plugin>.
PLUGINS=(junit engflow oncall security)
package() {
    case "$1" in
        junit | oncall | security) echo "crusti-$1-plugin" ;;
        *) echo "crusti-$1" ;;
    esac
}

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
cd "$(dirname "${BASH_SOURCE[0]}")"
# Checked before anything is built, because the manifests are read with node at the end.
if ! command -v node > /dev/null || [[ "$(node -p 'process.versions.node.split(".")[0]')" -lt 18 ]]; then
    echo "plugins.sh: node 18 or later is needed to read the plugins' manifests (assemble.js)" >&2
    exit 1
fi

# The directory cargo builds into.
TARGET=$(cargo metadata --format-version=1 --no-deps --locked | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
if [[ -z "$TARGET" ]]; then
    echo "plugins.sh: cargo did not say where it builds to" >&2
    exit 1
fi
# sha256sum, or shasum where there is none.
hashed() {
    if command -v sha256sum > /dev/null; then
        sha256sum "$1"
    else
        shasum -a 256 "$1"
    fi
}

built=()
for plugin in "${PLUGINS[@]}"; do
    package=$(package "$plugin")
    cargo build --release --locked --target wasm32-unknown-unknown -p "$package"
    wasm="${TARGET}/wasm32-unknown-unknown/release/${package//-/_}.wasm"
    hash=$(hashed "$wasm" | cut -c1-16)
    cp "$wasm" "${OUT}/plugin-${plugin}-${hash}.wasm"
    built+=("plugin-${plugin}-${hash}.wasm")
done

# The load order and the data to preload, from the manifests.
assembled=$(node "$(pwd)/assemble.js" "${built[@]/#/${OUT}/}")
ordered=$(sed -n 1p <<< "$assembled")
preload=$(sed -n 2p <<< "$assembled")

# Whatever the page listed before is replaced, so this can be run again on the same directory.
PAGE="${OUT}/index.html"
if [[ -f "$PAGE" ]]; then
    sed -e "s|<meta name=\"crusti-plugins\" content=\"[^\"]*\">|<meta name=\"crusti-plugins\" content=\"${ordered}\">|" \
        -e "s|<meta name=\"crusti-preload-plugins\" content=\"[^\"]*\">|<meta name=\"crusti-preload-plugins\" content=\"${preload}\">|" "$PAGE" > "${PAGE}.new"
    if ! grep -q "name=\"crusti-plugins\" content=\"${ordered}\"" "${PAGE}.new" || ! grep -q "name=\"crusti-preload-plugins\" content=\"${preload}\"" "${PAGE}.new"; then
        rm -f "${PAGE}.new"
        echo "plugins.sh: ${PAGE} has nowhere to list the plugins, or what to fetch for them" >&2
        exit 1
    fi
    mv "${PAGE}.new" "$PAGE"
fi

# The plugins of an earlier run, once the page no longer lists them.
for old in "${OUT}"/plugin-*.wasm; do
    [[ " ${built[*]} " == *" $(basename "$old") "* ]] || rm -f "$old"
done
