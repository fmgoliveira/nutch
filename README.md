# Nutch

A native Windows notch: one acrylic island at the top of the screen that replaces the YASB bar. Built in Rust on the Windows compositor for near-zero idle CPU and under 25 MB of RAM.

- **Visual reference:** open `docs/blueprint.html` in a browser (live animated preview, plan and design system).
- **Decisions:** `docs/DECISIONS.md`
- **Architecture and budgets:** `docs/ARCHITECTURE.md`
- **Design system:** `docs/DESIGN.md`, `docs/design/tokens.yaml`
- **Config:** `docs/CONFIG.md`, `docs/examples/config.yaml`
- **Tasks:** `tasks/README.md` (each task = the GitHub issue with the same number)
- **Agent rules:** `CLAUDE.md`

## Install

Unpack a release zip and run, in that folder:

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1
```

It installs to `%LOCALAPPDATA%\Programs\nutch`, asks for administrator rights once to trust the release's certificate (the sparse package needs it, D22), lists Nutch in Settings > Apps and the Start menu, starts Nutch with Windows and starts it. Uninstalling it from Settings > Apps (or running `uninstall.ps1` in that folder) undoes it and leaves the config.

A release is built by pushing a `v*` tag (`.github/workflows/release.yml`), or locally with `tools/release.ps1` after `cargo build --release`. A local build gets its package identity from `tools/dev-cert.ps1`.

Status: Phases 0 to 3 are implemented.

Regenerate task files after editing `tools/tasks.py`: `python tools/tasks.py`.
