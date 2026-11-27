# Working on Nutch

Nutch is a native Windows "notch" (Dynamic Island style) that replaces the YASB status bar. Read these before any task:

1. `docs/DECISIONS.md`: what is decided and what is still open. Never contradict it.
2. `docs/ARCHITECTURE.md`: crates, threads, data flow, Windows APIs per feature.
3. `docs/DESIGN.md` and `docs/design/tokens.yaml`: every size, color, radius, duration and spring. Do not hard-code values that exist as tokens.
4. `docs/CONFIG.md`: the config schema. A new option must be added to the schema, to the settings app and to this doc in the same PR.
5. `docs/blueprint.html`: the visual reference with a live preview. Open it in a browser.
6. `docs/reference/yasb-config.yaml`: the YASB setup Nutch replaces. Use it for parity details (labels, thresholds, callbacks).
7. `tasks/`: every task spec; each has a matching GitHub issue with the same number.

## Rules

- **Ask, don't invent.** If an issue, a doc or the code doesn't answer a question that changes behavior, look, data shown, config keys or dependencies, stop and ask in the issue: write a comment that starts with `QUESTION:`, add the `needs-decision` label, and work on the other parts meanwhile. Choosing private helper names, file layout inside a crate, and test structure is fine without asking.
- **Resource budget is a feature.** Every PR that touches runtime code states the measured idle private working set and idle CPU (see `docs/ARCHITECTURE.md#budgets` and `tools/perf.ps1` once it exists). A PR that breaks a budget is not done.
- **No polling unless the issue says so.** Use the event API named in the issue. If it doesn't work, ask before falling back to polling.
- **No per-frame app work for animation.** Animations are Composition animations (springs, keyframes, expressions) that run in DWM. Do not drive properties from a timer.
- **No new heavy dependencies** (tokio, a GUI toolkit in the island process, a browser engine, an HTTP client other than `ureq`) without asking.
- **Scope.** Do only what the issue lists under "In scope". Note anything else you find as a new issue proposal in a comment.
- **Done means:** builds on `windows-latest` CI, `cargo fmt --check` and `cargo clippy -- -D warnings` clean, unit tests for pure logic, the issue's acceptance criteria checked off in the PR description, docs updated.

## Commands

```
cargo build --release          # the whole workspace: nutch.exe needs nutch_trayhook.dll beside it
cargo run -p nutch -- --config docs/examples/config.yaml
cargo run -p nutch-settings
cargo test --workspace
```
