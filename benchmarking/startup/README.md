# startup

Region capture, from the trigger to the first overlay frame on screen, for ShareX-Lite against ShareX Rust (GPUI), and
optionally ShareX Avalonia (C#/.NET), on Linux/Hyprland. `bench.py` (Python 3, standard library only) runs the release
builds, interleaved, and writes one `results.json`. It follows the planning repo's R003 §7 where it fits Linux; the differences are listed below.

```sh
python3 benchmarking/startup/bench.py --lite DIR --rust DIR [--avalonia DIR [--avalonia-src CHECKOUT]] --work SCRATCH --out results.json [--meta JSON]
```

Without `--avalonia` the run is the original two-app run. With it, `results.json` gets an `avalonia` key and
`meta.avalonia` (dotnet SDK, the runtime bundled in the publish, source commit, publish size).

`DIR` holds that build's release `sharex` and `sharex-trigger`. The script copies them into `SCRATCH/<app>/` and runs
each with `-portable`, so each app has its own fresh data folder (seeded with `ShowStartScreen=false`, no update check,
silent start) and its own single-instance channel. It stops if a `sharex` process (any case) it did not start is running.

### ShareX Avalonia

Build it from a `ShareX/ShareX` checkout of `cross-platform` without touching the checkout, the way
`Scripts/install-linux.sh` does (self-contained, not trimmed; the project turns on ReadyToRun for a runtime-specific
publish):

```sh
dotnet publish ShareX/ShareX.csproj -c Release -r linux-x64 --self-contained true -p:Platform=x64 \
  -p:PublishTrimmed=false -p:DebugType=none -p:DebugSymbols=false -o STAGING/avalonia
```

`DIR` is that publish folder; the script copies all of it into `SCRATCH/avalonia/`. How it maps onto the scenarios:

| | ShareX-Lite, ShareX Rust | ShareX Avalonia |
| --- | --- | --- |
| Cold | `sharex -portable -RectangleRegion` | `ShareX -portable -RectangleRegion` |
| Hotkey | `sharex-trigger -portable -RectangleRegion` | `ShareX -portable -RectangleRegion` (a second full .NET process that forwards over the single-instance pipe and exits; there is no light trigger binary) |
| Overlay | layer surface `nsh-overlay` / `sharex-region` | layer surface `sharex-region-capture` (native `zwlr_layer_shell_v1` overlay) |
| Main window | first `openwindow>>` | first `openwindow>>` titled `ShareX ...` (an untitled helper window opens and closes just before it) |
| Data folder | `SCRATCH/<app>/ShareX/` | `SCRATCH/avalonia/ShareX-Personal/` (`-portable` uses `ShareX-Personal` because the executable is named `ShareX`) |

Seed: the same `ApplicationConfig.json` as the others, plus `DisableHotkeys` and `DisableUpload` so it registers no
global shortcut with the portal and cannot contact a host. The window title says `Dev Portable` for a local build.
Hotkeys are not used by any app here; the trigger is the command line.

## Method

1. **Clock.** A thread reads Hyprland's event socket (`.socket2.sock`) and stamps each line with `CLOCK_MONOTONIC`.
   The end of a run is `openlayer>>` for the app's region overlay (`nsh-overlay` for ShareX-Lite, `sharex-region` for
   ShareX Rust). A Wayland surface maps only after its first buffer is committed, so this is "first overlay frame
   handed to the compositor". It is not scanout: add roughly one frame (about 17 ms at 60 Hz) for the pixels to reach
   the panel. The apps' own logs are not used.
2. **Triggers.** Cold: the stamp is taken just before spawning `sharex -portable -RectangleRegion` with the app not
   running. First and warm hotkey: the stamp is taken just before spawning `sharex-trigger -portable -RectangleRegion`,
   which forwards the job to the running instance over its single-instance IPC. This is what a compositor key binding
   runs (`bind = ..., exec, sharex-trigger -RectangleRegion`), and it is the same for both apps. The in-app portal
   shortcut is not used: it would need a registered shortcut in the user's portal, and the two apps would differ. The
   trigger's own process start is inside the measured time for both.
3. **Scenarios, N.** Cold 10 (app killed between runs). First hotkey 6 (app started silent, idle 4 s, then one
   capture). Warm 15 (all apps resident, A, B, C, A, B, C). Main window 5 (extra: start with no job, first `openwindow`).
   One warm-up run per scenario is run and dropped. Runs alternate between the apps. Cold runs are cold for the
   process, not for the disk: the page cache is warm (dropping caches needs root).
4. **Close.** After the map, `wtype -k Escape` closes the overlay, so nothing is captured or saved. The script waits
   for `closelayer>>` before the next run.
5. **Memory.** After the first capture closes and the app idles for 1.5 s, `/proc/<pid>/smaps_rollup`:
   `Private_Clean + Private_Dirty` (the analogue of the Windows private working set), plus PSS and RSS. Median over
   the 6 first-hotkey runs. For ShareX Avalonia this includes the managed heap and the runtime's own mappings (the
   JIT, ReadyToRun code, GC), which the Rust apps have no counterpart of: compare it as "what the process costs", not
   as application data. The apps' memory after the 16 warm captures is also recorded.

## What it does not measure

Scanout (see 1), disk-cold starts, a second monitor or other scale factors, GPU time per frame, or what the overlay
draws (a magnifier, a screenshot backdrop); both apps run the overlay they ship. The hotkey path includes a process
spawn, which for ShareX Avalonia is a whole .NET start. `hypr-computer`'s headless screen was not used: it is its own compositor without Hyprland's event socket.
Hardware, governor, commits and the compositor are in `results.json`.

## Results, 16 December 2026

ShareX-Lite 44db6648d (Native Shell) against ShareX Rust 3e668af58 (GPUI) on Hyprland, release builds. Every sample is in
[`results-2026-12-16.json`](results-2026-12-16.json).

![ShareX Rust vs ShareX-Lite region capture](results-2026-12-16.png)

## Results, 16 December 2026: three apps

ShareX-Lite 8612a683a (Native Shell, with the thumbnail worker pool), ShareX Rust 3e668af58 (GPUI) and ShareX Avalonia
640199c44 (cross-platform branch, .NET 11 self-contained ReadyToRun). Every sample is in
[`results-2026-12-16-three-apps.json`](results-2026-12-16-three-apps.json).

![ShareX Avalonia vs ShareX Rust vs ShareX-Lite region capture](results-2026-12-16-three-apps.png)
