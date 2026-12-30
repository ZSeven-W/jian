"""Only interact with our own X11 client inside the hosted job's private Xvfb."""
import json
import math
import os
from pathlib import Path
import subprocess
import time


def hosted(env):
    display = env.get("DISPLAY", "")
    return (env.get("GITHUB_ACTIONS") == "true"
            and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("JIAN_CI_DISPLAY") == display
            and display.startswith(":") and display[1:].isdigit()
            and int(display[1:]) >= 90)


def matches(data, width, purple):
    # Xvfb 24-bit BGRX. Sample well inside each background, clear of text.
    b, g, r = (203, 48, 137) if purple else (87, 135, 16)
    for row in range(10):
        for col in range(10):
            offset = ((63 + row * 54) * width + 62 + col * 80) * 4
            if any(abs(data[offset + i] - c) > 6 for i, c in enumerate((b, g, r))):
                return False
    return True


def quantiles(values):
    ordered = sorted(values)
    return {f"p{q}": round(ordered[math.ceil(q * len(values) / 100) - 1], 3)
            for q in (50, 95)}


def trial(binary):
    from Xlib import display, X, XK, Xatom
    from Xlib.ext import xtest
    conn = display.Display()
    pid_atom = conn.intern_atom("_NET_WM_PID")
    title = conn.intern_atom("_NET_WM_NAME")
    code = conn.keysym_to_keycode(XK.string_to_keysym("Return"))
    start = time.monotonic()
    process = subprocess.Popen([binary])
    try:
        def check(t0, phase):
            if process.poll() is not None:
                raise RuntimeError(f"grid exited {process.returncode}")
            if time.monotonic() - t0 > 30:
                raise TimeoutError(f"Timed out waiting for {phase} on dedicated Xvfb")

        def find():
            for w in conn.screen().root.query_tree().children:
                if w.get_attributes().map_state != X.IsViewable:
                    continue
                pid = w.get_full_property(pid_atom, Xatom.CARDINAL)
                name = w.get_full_property(title, X.AnyPropertyType)
                if pid and pid.value[0] == process.pid and name and name.value == b"JianHostedGrid":
                    return w

        while (window := find()) is None:
            check(start, "mapped PID and title")
            time.sleep(.002)
        mapped_ms = (time.monotonic() - start) * 1000
        print(f"Matched grid PID {process.pid} after {mapped_ms:.1f}ms", flush=True)
        shape = window.get_geometry()
        if (shape.width, shape.height, shape.depth) != (900, 640, 24):
            raise RuntimeError(f"unexpected grid geometry {shape}")

        def observe(t0, purple):
            while True:
                check(t0, "purple cells" if purple else "green cells")
                data = window.get_image(0, 0, 900, 560, X.ZPixmap, 0xffffffff).data
                if matches(data, 900, purple):
                    return (time.monotonic() - t0) * 1000
                time.sleep(.001)

        grid_ms = observe(start, False)
        print(f"All 100 cells after {grid_ms:.1f}ms", flush=True)
        window.set_input_focus(X.RevertToParent, X.CurrentTime)
        conn.sync()
        keys = []
        for i in range(20):
            time.sleep(.04)
            if conn.get_input_focus().focus != window:
                raise RuntimeError("grid lost focus, refusing input")
            t0 = time.monotonic()
            xtest.fake_input(conn, X.KeyPress, code)
            xtest.fake_input(conn, X.KeyRelease, code)
            conn.flush()
            keys.append(observe(t0, i % 2 == 0))
        return dict(mapped_ms=mapped_ms, grid_ms=grid_ms, keys_ms=keys)
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=4)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        conn.close()


def main():
    if not hosted(os.environ):
        raise SystemExit("Only available on a private hosted Xvfb display")
    result = dict(sha=os.environ["GITHUB_SHA"], backend="X11 / Xvfb / Mesa Vulkan",
                  unit="ms", method="process launch to mapped X window and all 100 cell backgrounds; "
                  "XTest Return to changed backgrounds including XGetImage overhead",
                  trials=[])
    path = Path("window-perf.json")
    for _ in range(3):
        row = trial("target/release/examples/ci_window")
        result["trials"].append(row)
        path.write_text(json.dumps(result, indent=2))
    trials = result["trials"]
    result["summary"] = {
        "window_mapped_ms": quantiles([t["mapped_ms"] for t in trials]),
        "grid_visible_ms": quantiles([t["grid_ms"] for t in trials]),
        "key_to_grid_ms": quantiles([ms for t in trials for ms in t["keys_ms"]]),
    }
    path.write_text(json.dumps(result, indent=2))
    print(result["summary"])
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print("### Xvfb / Vulkan software rendering (3 launches, 60 keys)\n", file=out)
        print("Metric (ms) | P50 | P95\n---|---:|---:", file=out)
        for name, metrics in result["summary"].items():
            print(f"{name} | {metrics['p50']} | {metrics['p95']}", file=out)
        print("\nIncludes X11 readback. Not a physical display latency measurement.", file=out)


if __name__ == "__main__":
    main()
