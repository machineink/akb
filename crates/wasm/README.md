# akb-wasm

WebAssembly bindings (`wasm-bindgen`) for the akb parser, validator, graph, search, LinkML and AI-XF.

Build with `wasm-pack build crates/wasm --target web` (or run `scripts/wasm-test.sh` in the repository).

## Bundles

A `Bundle` is built in memory; nothing touches a filesystem or the network.

```js
const b = new Bundle({ 'index.md': '---\nokf_version: "0.3"\n---\n', 'a.md': '---\ntype: Note\n---\n' });
const layer = Bundle.fromLayer(new Uint8Array(await (await fetch(blobUrl)).arrayBuffer()));
```

- `new Bundle(files: {[path]: string | null}, root?: string)`: from file texts (`null` for an
  asset).
- `Bundle.fromLayer(bytes: Uint8Array, root?: string)`: from an akb OCI bundle layer
  (`application/vnd.oci.image.layer.v1.tar+gzip`, as `akb push` packs it), decompressed in
  memory with pure-Rust code. Files that are not UTF-8 become assets. It throws on a layer that
  is not tar+gzip, on an entry with an absolute path, `..`, a backslash or NUL, on symbolic and
  hard links, devices and FIFOs, and on a layer over 256 MiB of file contents or 100 000
  entries.
- `bundle.neighborhood(id: string, depth: number)`: the subgraph within `depth` typed edges of
  a concept (by `id`, alias or OKF path ID), following edges in both directions:
  `{nodes: [{id, path, type, title, status, trustTier, depth}], edges}`. Edges have the shape of
  `typedGraph().edges`: every edge between two nodes, plus edges from a node closer than `depth`
  to a remote or unresolved target. `undefined` when no concept matches.

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. Licensed under Apache-2.0.
