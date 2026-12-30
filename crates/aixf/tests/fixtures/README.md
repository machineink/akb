# rusalka-aixf test fixtures

Copied from the AI-XF reference repository (`DavidROliverBA/ai-xf-format`, MIT License,
Copyright (c) 2026 David R Oliver):

- `canonical/adversarial`, `canonical/frontmatter-end`, `canonical/knowledgex`:
  `experiments/e13-canonical/fixtures/` (Appendix D, E13 and v0.6.2).
- `e15/`: `experiments/e15-precedence/fixtures/` with `cases.json` and `cases-followup.json`,
  the expected outcomes of the §9.2 resolution order (E15).

Written for this crate:

- `canonical/extra/numbers.md`: numbers, look-alike strings and key orders.
- `canonical-hashes.json`: the content hash `tools/ai-xf-canon.py` gives every concept file
  under `testdata/` and this directory. Regenerate from the workspace root with PyYAML installed:

  ```
  python3 crates/aixf/tests/fixtures/regen-canonical-hashes.py <ai-xf-format>/tools/ai-xf-canon.py
  ```
