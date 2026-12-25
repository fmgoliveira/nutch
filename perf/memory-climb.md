# The memory climb of 0.7.0

Measured 2026-12-23 on the same machine as the milestones, with Francisco's config, two 4K
monitors and a linked phone. Private bytes in MiB. The parts were measured one by one in small
programs that did only that. `cargo run --release -p nutch-providers --example watch_memory --
<process id> <minutes> <seconds>` follows a running Nutch without touching it.

0.7.0 read 33.1 after 16 minutes and 41.5 after four hours. No single thing leaked. Several
kept a few MB each after their first use:

| What | Kept in the island before | Now |
|---|---|---|
| Windows Update agent | 2 to 3, with a peak near 48 | a helper that ends with the answer |
| GPU counters (PDH) | 5 | 0.2; read by the helper that already held NVML |
| The shell's app icons | 3 to 5 | under 0.1; a helper per round of icons |
| `DeviceWatcher` for connected Bluetooth devices, whose text filter loads Windows Search's language libraries | 3.9 | 0.3; `DevCreateObjectQuery` |

The build with all four changes read 25.4 at its start and 23.0 after five minutes, a winget and
a Windows Update check included.

Opening the Bluetooth device list still used `DeviceWatcher` in 0.7.1, and the libraries came back
with it. In a program that only lists the paired and nearby devices for 30 seconds, that kept 3.1;
the same list through `DevCreateObjectQuery` keeps 0.4 and finds the same paired devices.

Also measured, and left alone: `winget upgrade` (0.05), 20 rebuilds of the islands (3),
15 restarts of each provider (under 0.8 each), trimming the heaps with
`HeapOptimizeResources` (gave back 0.2 at most).
