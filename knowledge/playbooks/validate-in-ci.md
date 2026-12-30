---
type: Playbook
id: validate-in-ci
title: Validate a bundle in CI
description: Fail pull requests on OKF errors and upload findings to GitHub code scanning.
tags:
  - ci
  - validation
generated:
  by: pi-agent/claude-opus-5-5
  at: 2026-12-30T00:00:00Z
links:
  - rel: references
    to: akb-cli
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
  - rel: references
    to: sarif-2-1-0
    by: pi-agent/claude-opus-5-5
    at: 2026-12-30T00:00:00Z
---

# Trigger

A pull request changes files under a bundle.

# Steps

1. Run `akb validate <bundle>`; exit code 1 fails the job.
2. Add `--promote <rule-id>` for warnings that should also fail.
3. For annotations: `akb validate <bundle> --format sarif --exit-zero > akb.sarif` and upload it
   with `github/codeql-action/upload-sarif`.

## Related

- references: [akb command line](../applications/akb-cli.md)
- references: [SARIF 2.1.0](../specs/sarif-2-1-0.md)
