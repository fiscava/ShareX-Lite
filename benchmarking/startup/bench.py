#!/usr/bin/env python3
"""Region-overlay startup benchmark for two or three ShareX builds on Hyprland. See README.md. Standard library only."""
import argparse, json, os, shutil, signal, socket, statistics, subprocess, sys, threading, time, datetime, re

NS = {"lite": "nsh-overlay", "rust": "sharex-region", "avalonia": "sharex-region-capture"}   # layer-shell namespace of each app's region overlay
SEED = {"ShowStartScreen": False, "ShowIconPackPrompt": False, "AutoCheckUpdate": False, "SilentRun": True}
AVALONIA_SEED = {"DisableHotkeys": True, "DisableUpload": True}   # no portal shortcut registration, no uploads (the trigger is the CLI, as for the others)
SETTLE = 4.0       # seconds an app idles after launch before the first trigger
MAP_TIMEOUT = 8.0


class Events:
    """Reads Hyprland's event socket on a thread; every line is kept with a monotonic timestamp."""
    def __init__(self):
        path = f"{os.environ['XDG_RUNTIME_DIR']}/hypr/{os.environ['HYPRLAND_INSTANCE_SIGNATURE']}/.socket2.sock"
        self.s = socket.socket(socket.AF_UNIX); self.s.connect(path)
        self.lines, self.cv, buf = [], threading.Condition(), b""
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        buf = b""
        while True:
            d = self.s.recv(65536)
            now = time.monotonic()
            if not d: return
            buf += d
            *done, buf = buf.split(b"\n")
            with self.cv:
                self.lines += [(now, l.decode(errors="replace")) for l in done]
                self.cv.notify_all()

    def wait(self, prefix, after, timeout):
        """First event line starting with `prefix` stamped at or after `after`; None on timeout."""
        end, i = time.monotonic() + timeout, 0
        with self.cv:
            while True:
                for t, l in self.lines[i:]:
                    if t >= after and l.startswith(prefix): return t
                i = len(self.lines)
                left = end - time.monotonic()
                if left <= 0: return None
                self.cv.wait(left)


OURS = set()   # pids of the sharex processes this script started


def foreign(ours):
    out = subprocess.run(["pgrep", "-xi", "sharex"], capture_output=True, text=True).stdout.split()
    return [p for p in map(int, out) if p not in ours]


class App:
    def __init__(self, name, folder, ev, workdir):
        self.name, self.ev, self.proc = name, ev, None
        self.dir = os.path.join(workdir, name)
        os.makedirs(self.dir, exist_ok=True)
        for b in ("sharex", "sharex-trigger"): shutil.copy2(os.path.join(folder, b), self.dir)

    def fresh_data(self, silent=True):
        shutil.rmtree(os.path.join(self.dir, "ShareX"), ignore_errors=True)
        os.makedirs(os.path.join(self.dir, "ShareX"))
        with open(os.path.join(self.dir, "ShareX", "ApplicationConfig.json"), "w") as f:
            json.dump({**SEED, "SilentRun": silent}, f)

    def launch(self, *args):
        bad = foreign(OURS)
        if bad: sys.exit(f"stop: a sharex process we did not start is running: {bad}")
        t0 = time.monotonic()
        self.proc = subprocess.Popen(["./sharex", "-portable", *args], cwd=self.dir, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        OURS.add(self.proc.pid)
        return t0

    def stop(self):
        if self.proc and self.proc.poll() is None:
            self.proc.terminate()
            try: self.proc.wait(5)
            except subprocess.TimeoutExpired: self.proc.kill(); self.proc.wait()
        self.proc = None

    def hotkey(self):
        t0 = time.monotonic()
        subprocess.Popen(["./sharex-trigger", "-portable", "-RectangleRegion"], cwd=self.dir).wait()
        return t0

    def measure(self, t0, esc=True):
        """Ms from t0 to the overlay's layer map; then Esc and wait for its unmap. None if it never mapped."""
        ns = "openlayer>>" + NS[self.name]
        t = self.ev.wait(ns, t0, MAP_TIMEOUT)
        mapped = None if t is None else (t - t0) * 1000
        if esc:
            time.sleep(0.15)
            subprocess.run(["wtype", "-k", "Escape"])
            if self.ev.wait("closelayer>>" + NS[self.name], t0, 4) is None: print(f"  {self.name}: overlay did not close", file=sys.stderr)
            time.sleep(0.3)
        return mapped

    def mem(self):
        d = {}
        for l in open(f"/proc/{self.proc.pid}/smaps_rollup"):
            k, _, v = l.partition(":")
            if k in ("Rss", "Pss", "Private_Clean", "Private_Dirty"): d[k] = int(v.split()[0]) / 1024
        return {"private_mb": d["Private_Clean"] + d["Private_Dirty"], "pss_mb": d["Pss"], "rss_mb": d["Rss"]}

    def main_window(self, t0):
        t = self.ev.wait("openwindow>>", t0, MAP_TIMEOUT)
        return None if t is None else (t - t0) * 1000


class AvaloniaApp(App):
    """ShareX Avalonia (C#/.NET): one self-contained publish folder, started as ./ShareX. -portable puts its data in
    ShareX-Personal next to the executable (a file named ShareX already exists there). There is no separate trigger
    binary: a second `ShareX -portable -RectangleRegion` forwards over the single-instance pipe and exits."""
    DATA = "ShareX-Personal"

    def __init__(self, name, folder, ev, workdir):
        self.name, self.ev, self.proc = name, ev, None
        self.dir = os.path.join(workdir, name)
        if not os.path.exists(os.path.join(self.dir, "ShareX")): shutil.copytree(folder, self.dir, symlinks=True)

    def fresh_data(self, silent=True):
        d = os.path.join(self.dir, self.DATA)
        shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
        with open(os.path.join(d, "ApplicationConfig.json"), "w") as f:
            json.dump({**SEED, **AVALONIA_SEED, "SilentRun": silent}, f)

    def launch(self, *args):
        bad = foreign(OURS)
        if bad: sys.exit(f"stop: a sharex process we did not start is running: {bad}")
        t0 = time.monotonic()
        self.proc = subprocess.Popen(["./ShareX", "-portable", *args], cwd=self.dir, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        OURS.add(self.proc.pid)
        return t0

    def hotkey(self):
        t0 = time.monotonic()
        subprocess.Popen(["./ShareX", "-portable", "-RectangleRegion"], cwd=self.dir, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).wait()
        return t0

    def main_window(self, t0):
        """The main window is `openwindow` with title "ShareX ..."; a short-lived untitled helper window also opens."""
        end = time.monotonic() + MAP_TIMEOUT
        while True:
            t = self.ev.wait("openwindow>>", t0, max(end - time.monotonic(), 0.01))
            if t is None: return None
            for tt, l in self.ev.lines:
                if tt == t and re.match(r"openwindow>>\w+,[^,]*,sharex,ShareX", l): return (t - t0) * 1000
            t0 = t + 1e-6   # not the main window: keep looking after it


def stats(v):
    v = [x for x in v if x is not None]
    return {"samples": v, "median": statistics.median(v), "min": min(v), "max": max(v)} if v else {"samples": [], "median": None}


def sh(cmd):
    return subprocess.run(cmd, shell=True, capture_output=True, text=True).stdout.strip()


def avalonia_meta(folder, src):
    """dotnet SDK, the runtime bundled in the self-contained publish, the app version and the source commit."""
    m = {"dotnet_sdk": sh("dotnet --version"), "memory_note": "private memory of a .NET app includes the managed heap and the JIT/R2R code"}
    try:
        deps = json.load(open(os.path.join(folder, "ShareX.deps.json")))
        m["runtime"] = next((k.split("/")[1] for k in deps["libraries"] if k.startswith(("runtimepack.Microsoft.NETCore.App.Runtime.", "Microsoft.NETCore.App.Runtime."))), None)
        m["self_contained"] = os.path.exists(os.path.join(folder, "libcoreclr.so"))
    except (OSError, ValueError, KeyError): pass
    if src: m["commit"] = sh(f"git -C '{src}' rev-parse --short=9 HEAD")
    m["publish_size_mb"] = round(sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(folder) for f in fs) / 2**20)
    return m


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--lite", required=True, help="folder with the ShareX-Lite release sharex and sharex-trigger")
    a.add_argument("--rust", required=True, help="folder with the ShareX Rust release sharex and sharex-trigger")
    a.add_argument("--avalonia", help="optional: publish folder of ShareX Avalonia (dotnet publish ... -r linux-x64), holding ./ShareX")
    a.add_argument("--avalonia-src", help="its git checkout, only to record the commit in the metadata")
    a.add_argument("--work", required=True, help="scratch folder; each app gets a portable data folder in it")
    a.add_argument("--out", required=True, help="results.json")
    a.add_argument("--cold", type=int, default=10); a.add_argument("--first", type=int, default=6)
    a.add_argument("--warm", type=int, default=15); a.add_argument("--window", type=int, default=5)
    a.add_argument("--meta", default="{}", help="JSON merged into the metadata (commits, rustc, sizes)")
    o = a.parse_args()
    ev = Events()
    apps = {n: App(n, d, ev, o.work) for n, d in (("lite", o.lite), ("rust", o.rust))}
    if o.avalonia: apps["avalonia"] = AvaloniaApp("avalonia", o.avalonia, ev, o.work)
    res = {n: {"cold": [], "first": [], "warm": [], "window": [], "mem_after_first": [], "mem_after_warm": None} for n in apps}
    failures = []

    def note(app, scen, v):
        if v is None: failures.append(f"{app} {scen}: no overlay mapped")
        return v

    # cold: the app is not running; start it with -RectangleRegion. Run 0 is the warm-up, dropped.
    for i in range(o.cold + 1):
        for n, app in apps.items():
            app.fresh_data(); t0 = app.launch("-RectangleRegion"); v = note(n, "cold", app.measure(t0))
            app.stop(); time.sleep(0.5)
            if i: res[n]["cold"].append(v)
        print(f"cold {i}", file=sys.stderr)

    # first hotkey: freshly started tray app, first capture; memory read after the capture closes and the app idles.
    for i in range(o.first + 1):
        for n, app in apps.items():
            app.fresh_data(); app.launch(); time.sleep(SETTLE)
            v = note(n, "first", app.measure(app.hotkey())); time.sleep(1.5)
            m = app.mem(); app.stop(); time.sleep(0.5)
            if i: res[n]["first"].append(v); res[n]["mem_after_first"].append(m)
        print(f"first {i}", file=sys.stderr)

    # warm: both apps resident in the tray, one capture already done in each (the dropped run 0), then A, B, A, B.
    for app in apps.values(): app.fresh_data(); app.launch()
    time.sleep(SETTLE)
    for i in range(o.warm + 1):
        for n, app in apps.items():
            v = note(n, "warm", app.measure(app.hotkey())); time.sleep(0.4)
            if i: res[n]["warm"].append(v)
        print(f"warm {i}", file=sys.stderr)
    time.sleep(1.5)
    for n, app in apps.items(): res[n]["mem_after_warm"] = app.mem(); app.stop()

    # main window: the app started with no job and the window not suppressed. Run 0 dropped.
    for i in range(o.window + 1):
        for n, app in apps.items():
            app.fresh_data(silent=False); t0 = app.launch(); v = note(n, "window", app.main_window(t0))
            app.stop(); time.sleep(0.5)
            if i: res[n]["window"].append(v)

    out = {}
    for n, r in res.items():
        priv = [m["private_mb"] for m in r["mem_after_first"]]
        out[n] = {"cold_ms": stats(r["cold"]), "first_hotkey_ms": stats(r["first"]), "warm_ms": stats(r["warm"]),
                  "main_window_ms": stats(r["window"]),
                  "memory_mb_after_first": {"private": stats(priv), "pss": stats([m["pss_mb"] for m in r["mem_after_first"]]),
                                            "rss": stats([m["rss_mb"] for m in r["mem_after_first"]])},
                  "memory_mb_after_warm": r["mem_after_warm"]}
    mon = json.loads(sh("hyprctl monitors -j"))[0]
    meta = {"date": datetime.date.today().isoformat(), "cpu": sh("lscpu | sed -n 's/^Model name:\\s*//p'"),
            "gpu": sh("lspci | grep -i vga"), "ram": sh("free -h | awk '/Mem:/{print $2}'"), "kernel": sh("uname -r"),
            "hyprland": sh("hyprctl version | head -1"), "monitor": f"{mon['width']}x{mon['height']} scale {mon['scale']}",
            "governor": sh("cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
            "n": {"cold": o.cold, "first_hotkey": o.first, "warm": o.warm, "main_window": o.window},
            "warmup_runs_dropped_per_scenario": 1, "build_profile": "release", "settle_s": SETTLE,
            "trigger": "cold: process spawn; first/warm: start of sharex-trigger -RectangleRegion (IPC forward, as a compositor key binding runs it)",
            "end_event": "Hyprland openlayer>> of the app's region overlay (first buffer committed), not scanout",
            "apps": list(apps), "failures": failures, **json.loads(o.meta)}
    if o.avalonia: meta["avalonia"] = avalonia_meta(o.avalonia, o.avalonia_src)
    json.dump({"meta": meta, "results": out}, open(o.out, "w"), indent=1)
    for n in out: print(n, {k: out[n][k].get("median") for k in ("cold_ms", "first_hotkey_ms", "warm_ms", "main_window_ms")}, out[n]["memory_mb_after_first"]["private"]["median"])


if __name__ == "__main__":
    main()
