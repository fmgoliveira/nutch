# Nutch

A native Windows notch: one acrylic island at the top of the screen that replaces the YASB bar. Built in Rust on the Windows compositor for near-zero idle CPU and under 25 MB of RAM.

- **Visual reference:** open `docs/blueprint.html` in a browser (live animated preview, plan and design system).
- **Decisions:** `docs/DECISIONS.md`
- **Architecture and budgets:** `docs/ARCHITECTURE.md`
- **Design system:** `docs/DESIGN.md`, `docs/design/tokens.yaml`
- **Config:** `docs/CONFIG.md`, `docs/examples/config.yaml`
- **Tasks:** `tasks/README.md` (each task = the GitHub issue with the same number)
- **Agent rules:** `CLAUDE.md`

Status: Phase 0 (issues #1–#7) and Phase 1 (#8–#26) are implemented; see `perf/m1.md` for the latest performance gate.

Regenerate task files after editing `tools/tasks.py`: `python tools/tasks.py`.
