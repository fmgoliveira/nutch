# Contributing to Nutch

Thanks for helping. Bug reports, ideas and pull requests are all welcome.

## Before you start

- **Bugs:** open an issue with the bug template. Say which Windows build you run (`winver`), how many monitors and at what scale, and attach the end of `%LOCALAPPDATA%\nutch\logs\nutch.log`.
- **Features:** open an issue first so we can agree on the shape before you write code. Nutch replaces a status bar on purpose with one small island, so not every widget fits.
- **Security problems:** do not open a public issue; see [SECURITY.md](SECURITY.md).

## Read these first

The docs are the spec. A change that contradicts them needs the doc changed in the same pull request, with a reason.

1. [`docs/DECISIONS.md`](docs/DECISIONS.md): what is decided and why.
2. [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md): crates, threads, data flow, the Windows APIs per feature, and the resource budgets.
3. [`docs/DESIGN.md`](docs/DESIGN.md) and [`docs/design/tokens.yaml`](docs/design/tokens.yaml): every size, colour, radius, duration and spring. Use the tokens; do not hard-code values that exist there.
4. [`docs/CONFIG.md`](docs/CONFIG.md): the config schema.

## Setting up

- Windows 11 23H2 or later.
- Rust via [rustup](https://rustup.rs); the toolchain in `rust-toolchain.toml` is installed on first build.
- Visual Studio 2022 Build Tools with "Desktop development with C++".

```powershell
cargo build --release          # the whole workspace: nutch.exe needs nutch_trayhook.dll beside it
cargo run -p nutch -- --config docs/examples/config.yaml
cargo run -p nutch-settings
cargo test --workspace
```

`nutch.exe` exits at once if another Nutch is running. In a debug build, set `NUTCH_SECOND=1` to run it beside your installed copy, or `NUTCH_SECOND=x,y,width,height` to also keep it to that rectangle of the screen, where it takes posted mouse messages instead of the mouse and leaves every key and the focus alone, for taking pictures of it. Debug builds also register F1 to F4 to morph the island and listen on `\\.\pipe\nutch-debug` (see `crates/nutch/src/debug_pipe.rs`).

## Rules for changes

- **Resource budget is a feature.** Idle private memory stays under 25 MB and idle CPU under 0.1% (`docs/ARCHITECTURE.md#budgets`). A pull request that touches runtime code states its measured numbers from `tools/perf.ps1`.
- **No polling** where Windows offers an event. If a source really must be sampled, it samples only while its data is on screen.
- **No per-frame work for animation.** Animations are Composition springs, keyframes or expressions that run in the compositor. Do not drive properties from a timer.
- **No heavy dependencies.** No async runtime, GUI toolkit in the island process, browser engine, or HTTP client other than `ureq` without discussing it first.
- **New config options** go into the Rust types, the settings app and `docs/CONFIG.md` in the same pull request. Regenerate the example schema with `cargo run -p nutch -- --print-schema > docs/examples/config.schema.json`.
- **Unit tests** for pure logic. `nutch-core` holds the logic with no Windows UI code so it can be tested.

## Pull requests

Before you open one, run:

```powershell
cargo fmt --check
cargo clippy --workspace -- -D warnings
cargo test --workspace
```

Keep a pull request to one change, describe what you saw before and after, and add a screenshot or short clip for anything visible. Fill in the template's checklist.

## License

Nutch is released under the [MIT license](LICENSE). By submitting a contribution you agree that it is released under the same license.

## Code of conduct

Everyone taking part agrees to the [Code of Conduct](CODE_OF_CONDUCT.md).
