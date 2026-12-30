// Node smoke test for the WASM bindings: node smoke.cjs <pkg-dir>
const assert = require('node:assert');
const path = require('node:path');
const okf = require(path.resolve(process.argv[2], 'rusalka_wasm.js'));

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
