// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
// Node smoke test for the WASM bindings: node smoke.cjs <pkg-dir>
const assert = require('node:assert');
const path = require('node:path');
const okf = require(path.resolve(process.argv[2], 'akb_wasm.js'));

assert.strictEqual(okf.okfVersion(), '0.3');
const b = new okf.Bundle({
  'index.md': '---\nokf_version: "0.3"\ntitle: Demo\n---\n',
  'tables/orders.md': '---\ntype: Table\ntitle: Orders\ndescription: One row per order.\ntags: [sales]\nverified: { by: "human:j", at: "2026-06-25T09:00:00Z" }\n---\n# Schema\nJoins [customers](customers.md) and [missing](nope.md).\n',
  'tables/customers.md': '---\ntype: Table\n---\nbody\n',
  'README.md': '# not a concept\n',
});
assert.deepStrictEqual(b.concepts().map(c => [c.id, c.trustTier]), [['tables/customers', 'unverified'], ['tables/orders', 'human-reviewed']]);
const r = b.validate({ nowMillis: Date.parse('2026-07-01T00:00:00Z') });
assert.strictEqual(r.valid, true);
assert.ok(r.findings.some(f => f.rule === 'okf/links/broken'));
assert.ok(r.findings.some(f => f.rule === 'okf/bundle/not-a-concept'));
assert.deepStrictEqual(b.graph().edges, [{ from: 'tables/orders', to: 'tables/customers', kinds: ['link'] }]);
assert.strictEqual(b.rank('orders', 3)[0].id, 'tables/orders');
assert.deepStrictEqual(okf.parseYaml('a: yes\nb: 010\n'), { a: 'yes', b: 10 });
assert.throws(() => okf.parseConcept('x.md', 'no frontmatter'));
if (okf.aixfLevel) {
  const level = okf.aixfLevel(b);
  assert.ok(level.level === null || typeof level.level === 'number');
}
console.log('wasm smoke test: ok');
const lv = b.linkmlValidate('okf');
assert.strictEqual(lv.valid, true);
const fmv = okf.linkmlValidateFrontmatter({ type: 'Attested Computation', title: 'x' });
assert.strictEqual(fmv.class, 'AttestedComputation');
assert.ok(fmv.issues.some(i => i.slot === 'runtime'));
assert.ok(okf.linkmlGenerate('shacl').includes('sh:NodeShape'));
console.log('wasm linkml: ok');
assert.strictEqual(okf.aixfLevel(b).level, 0);
const h = okf.aixfContentHash('---\ntype: Note\n---\nbody\n');
assert.match(h, /^sha256:[0-9a-f]{64}$/);
assert.strictEqual(okf.aixfCanonicalize('---\ntitle: x\ntype: Note\n---\nbody'), '---\ntype: Note\ntitle: x\n---\n\nbody\n');
console.log('wasm aixf: ok');

// Bundle.fromLayer: a tar+gzip layer written here with a minimal ustar writer.
const zlib = require('node:zlib');
const fs = require('node:fs');
function tarGz(entries) {
  const blocks = [];
  for (const { name, data = '', type = '0', link = '' } of entries) {
    const body = Buffer.from(data);
    const h = Buffer.alloc(512);
    const put = (s, off, len) => h.write(s, off, len, 'latin1');
    const octal = (n, len) => n.toString(8).padStart(len - 1, '0') + '\0';
    put(name, 0, 100);
    put(octal(type === '5' ? 0o755 : 0o644, 8), 100, 8);
    put(octal(0, 8), 108, 8);
    put(octal(0, 8), 116, 8);
    put(octal(type === '0' ? body.length : 0, 12), 124, 12);
    put(octal(0, 12), 136, 12);
    put('        ', 148, 8);
    put(type, 156, 1);
    put(link, 157, 100);
    put('ustar\0' + '00', 257, 8);
    put(octal(h.reduce((a, b) => a + b, 0), 7) + ' ', 148, 8);
    blocks.push(h);
    if (type === '0') blocks.push(body, Buffer.alloc((512 - (body.length % 512)) % 512));
  }
  blocks.push(Buffer.alloc(1024));
  return new Uint8Array(zlib.gzipSync(Buffer.concat(blocks)));
}
const layer = tarGz([
  { name: 'notes/', type: '5' },
  { name: 'index.md', data: '---\nokf_version: "0.3"\ntitle: Layer\n---\n' },
  { name: '.okf/ontology.yaml', data: 'ontologies:\n  - prefix: ex\n    iri: "https://example.org/ns#"\ntype_map:\n  Note: ex:Note\n' },
  { name: 'ontology/tax.ttl', data: '@prefix skos: <http://www.w3.org/2004/02/skos/core#> .\n@prefix ex: <https://example.org/ns#> .\nex:Note skos:broader ex:Document .\nex:Document skos:prefLabel "Document" .\n' },
  { name: 'notes/a.md', data: '---\ntype: Note\nid: a\nlinks:\n  - rel: depends-on\n    to: b\n---\n' },
  { name: 'notes/b.md', data: '---\ntype: Note\nid: b\nx-okf-class: ex:Memo\nlinks:\n  - rel: part-of\n    to: c\n---\n' },
  { name: 'notes/c.md', data: '---\ntype: Note\nid: c\n---\n' },
]);
const lb = okf.Bundle.fromLayer(layer);
assert.deepStrictEqual(lb.concepts().map(c => c.id), ['notes/a', 'notes/b', 'notes/c']);
assert.strictEqual(lb.metadata().title, 'Layer');
assert.throws(() => okf.Bundle.fromLayer(tarGz([{ name: 'evil.md', type: '2', link: '/etc/passwd' }])), /symbolic link/);
assert.throws(() => okf.Bundle.fromLayer(tarGz([{ name: '../evil.md', data: 'x' }])), /leaves the bundle/);
assert.throws(() => okf.Bundle.fromLayer(new Uint8Array([1, 2, 3])), /not a tar\+gzip/);
const nb = lb.neighborhood('a', 1);
assert.deepStrictEqual(nb.nodes.map(n => [n.id, n.depth]), [['a', 0], ['b', 1]]);
assert.deepStrictEqual(nb.edges.map(e => `${e.from} ${e.rel} ${e.to.id}`), ['a depends-on b', 'b depended-on-by a']);
assert.deepStrictEqual(lb.neighborhood('notes/a', 2).nodes.map(n => n.id), ['a', 'b', 'c']);
assert.strictEqual(lb.neighborhood('missing', 1), undefined);
const th = lb.typeHierarchy();
assert.deepStrictEqual(th.types, [{ type: 'Note', count: 3, class: 'ex:Note', classIri: 'https://example.org/ns#Note', classSource: 'ontology-registry', overrides: [{ id: 'b', class: 'ex:Memo', classIri: 'https://example.org/ns#Memo' }] }]);
assert.deepStrictEqual(th.skos, [{ iri: 'https://example.org/ns#Document', curie: 'ex:Document', label: 'Document', children: [{ iri: 'https://example.org/ns#Note', curie: 'ex:Note', children: [] }] }]);
assert.deepStrictEqual(th.sources, [{ path: 'ontology/tax.ttl', triples: 2 }]);
// The repository's own knowledge bundle, when the test runs from a checkout.
const kdir = path.resolve(__dirname, '../../../knowledge');
if (fs.existsSync(path.join(kdir, 'manifest.ai-xf.yaml'))) {
  const walk = (dir, rel = '') => fs.readdirSync(dir, { withFileTypes: true })
    .filter(d => !d.name.startsWith('.') || (rel === '' && d.name === '.okf'))
    .sort((a, b) => (a.name < b.name ? -1 : 1))
    .flatMap(d => d.isDirectory()
      ? walk(path.join(dir, d.name), `${rel}${d.name}/`)
      : [{ name: `${rel}${d.name}`, data: fs.readFileSync(path.join(dir, d.name)) }]);
  const kb = okf.Bundle.fromLayer(tarGz(walk(kdir)));
  assert.ok(kb.concepts().length > 10);
  assert.ok(kb.neighborhood('akb-wasm', 1).edges.length > 0);
  const kh = kb.typeHierarchy();
  assert.ok(kh.sources.length >= 7 && kh.sources.every(s => typeof s.triples === 'number'));
  assert.strictEqual(kh.types.find(t => t.type === 'Term').classIri, 'http://www.w3.org/2004/02/skos/core#Concept');
}
console.log('wasm fromLayer, neighborhood, typeHierarchy: ok');
