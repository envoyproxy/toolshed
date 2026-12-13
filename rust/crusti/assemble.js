#!/usr/bin/env node
// Reads the manifests of built plugins and prints how a site should load them.
// `plugins.sh` runs this.
//
//   assemble.js <plugin.wasm>...
//
// It prints two lines. The first is the files in load order: each plugin comes after the
// plugins it needs or wants, and the given order is kept otherwise. The second is the data
// to fetch while the page loads, as paths under the site's data, from each manifest's
// `preload` list. `{month}` in a path stands for the current month, and `{last}` for the
// month before it.

"use strict";

const fs = require("fs");
const path = require("path");

// Returns a plugin's manifest. The plugin is not asked anything else, so its imports are
// never called.
function manifest(file) {
    const module = new WebAssembly.Module(fs.readFileSync(file));
    const imports = {};
    for (const wanted of WebAssembly.Module.imports(module)) {
        if (wanted.kind !== "function") {
            throw new Error(`${file} imports ${wanted.module}.${wanted.name}, which is not a function`);
        }
        imports[wanted.module] = imports[wanted.module] || {};
        imports[wanted.module][wanted.name] = () => 0;
    }
    const plugin = new WebAssembly.Instance(module, imports).exports;
    const at = plugin.crusti_plugin() >>> 0;
    const memory = new DataView(plugin.memory.buffer);
    const length = memory.getUint32(at, true);
    return JSON.parse(Buffer.from(plugin.memory.buffer, at + 4, length).toString("utf8"));
}

const plugins = process.argv.slice(2).map(file => ({ file, manifest: manifest(file) }));
if (!plugins.length) {
    console.error("Usage: assemble.js <plugin.wasm>...");
    process.exit(1);
}

// Place each plugin after the plugins it needs or wants. Plugins in a cycle cannot all be
// after each other, so the cycle is cut where it comes back to a plugin already being placed.
const ordered = [];
const place = (plugin, above) => {
    if (ordered.includes(plugin) || above.includes(plugin)) {
        return;
    }
    const uses = [...(plugin.manifest.needs || []), ...(plugin.manifest.wants || [])];
    for (const other of plugins.filter(other => uses.includes(other.manifest.name))) {
        place(other, [...above, plugin]);
    }
    ordered.push(plugin);
};
plugins.forEach(plugin => place(plugin, []));

// Where the core keeps the kinds of its own that a plugin can preload.
const CORE = { "crusti/reports": "stats/month/", "crusti/labels": "labels" };

const preload = [];
for (const { file, manifest: { data = [], reads = [], preload: listed = [] } } of ordered) {
    for (const entry of listed) {
        // `<kind>` is this month's file, and `<kind>@last` is last month's.
        const [kind, when = "month", ...rest] = entry.split("@");
        const own = data.find(read => read.kind === kind);
        const at = own ? own.at : reads.includes(kind) ? CORE[kind] : undefined;
        if (at === undefined || rest.length || !["month", "last"].includes(when)) {
            throw new Error(`${file} preloads ${entry}, which is not data it reads, or not a month it can name`);
        }
        // A directory kind must have one file per month. Any other kind is one file, and
        // has no last month.
        if (!at.endsWith("/") && when === "last") {
            throw new Error(`${file} preloads ${entry}, but ${kind} is one file and has no last month`);
        }
        const path = at.endsWith("/") ? `${at}{${when}}.json` : `${at}.json`;
        if (!preload.includes(path)) {
            preload.push(path);
        }
    }
}

console.log(ordered.map(plugin => path.basename(plugin.file)).join(" "));
console.log(preload.join(" "));
