# startup

Region capture, from the trigger to the first overlay frame on screen, for ShareX-Lite against ShareX Rust (GPUI), on
Linux/Hyprland. `bench.py` (Python 3, standard library only) runs both release builds, interleaved, and writes one
`results.json`. It follows the planning repo's R003 §7 where it fits Linux; the differences are listed below.

```sh
python3 benchmarking/startup/bench.py --lite DIR --rust DIR --work SCRATCH --out results.json [--meta JSON]
```

`DIR` holds that build's release `sharex` and `sharex-trigger`. The script copies them into `SCRATCH/<app>/` and runs
each with `-portable`, so each app has its own fresh data folder (seeded with `ShowStartScreen=false`, no update check,
silent start) and its own single-instance channel. It stops if a `sharex` process it did not start is running.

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
   capture). Warm 15 (both apps resident, A, B, A, B). Main window 5 (extra: start with no job, first `openwindow`).
   One warm-up run per scenario is run and dropped. Runs alternate between the apps. Cold runs are cold for the
   process, not for the disk: the page cache is warm (dropping caches needs root).
4. **Close.** After the map, `wtype -k Escape` closes the overlay, so nothing is captured or saved. The script waits
   for `closelayer>>` before the next run.
5. **Memory.** After the first capture closes and the app idles for 1.5 s, `/proc/<pid>/smaps_rollup`:
   `Private_Clean + Private_Dirty` (the analogue of the Windows private working set), plus PSS and RSS. Median over
   the 6 first-hotkey runs. The apps' memory after the 16 warm captures is also recorded.

## What it does not measure

Scanout (see 1), disk-cold starts, a second monitor or other scale factors, GPU time per frame, or what the overlay
draws (a magnifier, a screenshot backdrop); both apps run the overlay they ship. The hotkey path includes a process
spawn. `hypr-computer`'s headless screen was not used: it is its own compositor without Hyprland's event socket.
Hardware, governor, commits and the compositor are in `results.json`.

## Results, 16 December 2026

ShareX-Lite 44db6648d (Native Shell) against ShareX Rust 3e668af58 (GPUI) on Hyprland, release builds. Every sample is in
[`results-2026-12-16.json`](results-2026-12-16.json).

![ShareX Rust vs ShareX-Lite region capture](results-2026-12-16.png)
