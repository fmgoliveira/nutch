## What and why

<!-- What this changes and why. Link the issue: "Closes #123". -->

## How it looks

<!-- For anything visible: a screenshot or short clip, before and after. -->

## Resource budget

<!-- For runtime changes: idle private memory and idle CPU from tools/perf.ps1. Write "n/a" for docs or tooling. -->

## Checklist

- [ ] `cargo fmt --check`, `cargo clippy --workspace -- -D warnings` and `cargo test --workspace` pass
- [ ] Unit tests for new pure logic
- [ ] Sizes, colours and timings come from `docs/design/tokens.yaml`
- [ ] New config options are in the types, the settings app and `docs/CONFIG.md`
- [ ] Docs updated where behaviour changed
