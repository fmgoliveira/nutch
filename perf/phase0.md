# Phase 0 performance gate

**Result: passes the budgets in `docs/ARCHITECTURE.md#budgets`.** One number needs reading with care: the total working set, which includes shared system DLL pages, is about 20 MB. The budgeted figure is private memory, which is far below that.

Measured 2026-11-26 with `tools/perf.ps1`, one sample per second.

Machine: Intel Core Ultra 7 155H (22 logical cores), Intel Arc and NVIDIA RTX 4050 Laptop, 31 GB RAM, Windows build 26300. The log of the first run shows two monitors (2880x1800 and 1920x1080, both at 134 dpi).

## Memory (MB, average / maximum)

| Run | Private bytes | Private working set | Total working set |
|---|---|---|---|
| Release as shipped, idle, 10 min | 6.8 / 7.0 | 3.8 / 3.9 | 20.1 / 20.2 |
| Release with `--features demo` (clock and icon), idle, 10 min | 7.7 / 7.7 | 4.2 / 4.2 | 22.9 / 23.1 |
| Debug, morphing continuously, 5 min | 7.7 / 7.8 | 4.2 / 4.3 | 23.3 / 23.4 |
| Budget | `PrivateMemorySize64` < 25 (target < 20) | | |

## CPU (% of all cores, average / maximum)

| Run | CPU | Budget |
|---|---|---|
| Release idle, 10 min | 0.000 / 0.000 | < 0.1 average |
| Release with demo content, idle, 10 min | 0.000 / 0.073 | < 0.1 average |
| Morphing every 600 ms, 5 min | 0.033 / 0.144 | ~0: no app-thread frames |

The CPU while morphing is the app starting new springs (about 500 morphs); the frames themselves run in DWM. DWM's own CPU and GPU cost was not measured.

## Other budgets

- Release binary: 211 KB (budget < 6 MB).
- Cold start, from the `starting` log line to the islands being shown on two monitors: usually 45-60 ms over six launches, one of 117 ms, and 440 ms for the first launch of the first measured run (budget < 150 ms). This is not the "first Commit" timestamp the budget table names; nothing logs that yet.

## How to repeat

```
cargo build --release -p nutch
tools/perf.ps1
cargo build -p nutch
tools/perf.ps1 -Animate -Minutes 5
```

Close other copies of Nutch first, and keep the lid open. The raw samples are written to `perf/*.csv` (not committed). `--config` is accepted but not read until config loading exists.

## Not verified in Phase 0

These acceptance criteria need hands on the machine and had not been checked when this was written:

- Plugging a monitor in or out and changing the display scale (#2). Rebuild on the display message was checked.
- Nothing in Alt+Tab or the taskbar, by eye (#2). The window styles are set.
- Battery saver and transparency effects switching to the solid surface, and GPU reset (#4).
- A physical click and wheel over and beside the island (#5). Window hit-testing was checked.
- Text at 100%, 125% and 150% (#6). Checked at 140%.
- CI itself (#1). The same commands pass locally.
