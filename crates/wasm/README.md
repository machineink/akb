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
- `bundle.typeHierarchy()`: `{types, skos, sources, truncated}`, read from the bundle's own
  files:
  - `types: [{type, count, class?, classIri?, classSource?, overrides}]`: each concept type
    with its class from the `type_map` of `.okf/ontology.yaml` (`classSource:
    "ontology-registry"`), else from the manifest's local `vocabularies.types` document
    (`"type-vocabulary"`); `overrides: [{id, class, classIri}]` lists concepts with
    `x-okf-class`. CURIEs expand with the registry's prefixes, then the Turtle files'
    `@prefix` declarations (`classIri` is `null` when the prefix is unknown).
  - `skos: [{iri, curie, label?, children}]`: the `skos:broader` / `skos:narrower` forest of
    the Turtle files under `.okf/ontologies/` and `ontology/`, labelled by `skos:prefLabel` or
    `rdfs:label`. Roots are terms without a broader term; a term under several broader terms
    appears under each, and cycles are cut. `truncated` is `true` when the forest was cut at
    20 000 nodes.
  - `sources: [{path, triples} | {path, error}]`: the Turtle files read; a file that does not
    parse contributes nothing.

Part of [akb](https://github.com/machineink/akb), the agentic knowledge base. Licensed under Apache-2.0.
