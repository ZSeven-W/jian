"""Only interact with our own X11 client inside the hosted job's private Xvfb."""
import json
import math
import os
import re
import select
import tempfile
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


# Pixel addresses are constant for the guarded 900-pixel-wide fixture.
SAMPLES = tuple(((63 + y*54)*900 + 62 + x*80)*4 for y in range(10) for x in range(10))
GREEN = bytes((87, 135, 16))
PURPLE = bytes((203, 48, 137))


def matches(data, width, purple, single=False):
    if width != 900 or len(data) < SAMPLES[-1] + 3:
        return False
    color = PURPLE if purple else GREEN
    for cell, offset in enumerate(SAMPLES):
        expected = PURPLE if single and cell == 45 else color
        pixel = data[offset:offset+3]
        if pixel != expected and any(abs(a-b) > 6 for a, b in zip(pixel, expected)):
            return False
    return True


def check_labels(data, width):
    # Check glyph ink separately on the same observed image. Sampling the
    # centre avoids confusing the light gutters with a rendered number.
    for row in range(10):
        for col in range(10):
            cx, cy = 90 + col * 80, 77 + row * 54
            if not any(min(data[i:i+3]) >= 185
                       for y in range(cy-12, cy+13)
                       for x in range(cx-20, cx+21)
                       for i in [4*(y*width+x)]):
                raise RuntimeError(f"No label in cell {row},{col}")


def quantiles(values):
    ordered = sorted(values)
    return {f"p{q}": round(ordered[math.ceil(q * len(values) / 100) - 1], 3)
            for q in (50, 95)}


def trial(binary, check_effects, event_driven=False):
    from Xlib import display, X, XK, Xatom
    from Xlib.ext import xtest
    conn = display.Display()
    pid_atom = conn.intern_atom("_NET_WM_PID")
    title = conn.intern_atom("_NET_WM_NAME")
    code = conn.keysym_to_keycode(XK.string_to_keysym("Return"))
    start = time.monotonic()
    trace = tempfile.TemporaryFile(mode="w+t")
    observer = None
    process = subprocess.Popen([binary], stderr=trace)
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

        polling = []
        def observe(t0, purple, single=False, trace_reads=False):
            read_times = []
            sleep_ms = 0.0
            while True:
                check(t0, "purple cells" if purple else "green cells")
                before = time.monotonic()
                data = window.get_image(0, 0, 900, 560, X.ZPixmap, 0xffffffff).data
                if trace_reads:
                    read_times.append((time.monotonic() - before) * 1000)
                if matches(data, 900, purple, single):
                    elapsed = (time.monotonic() - t0) * 1000
                    # Keep the historical 900x560 timed read unchanged. The
                    # bottom row's labels extend below it, so fetch the last
                    # strip after capturing the timestamp.
                    tail = window.get_image(0, 560, 900, 20, X.ZPixmap, 0xffffffff)
                    check_labels(data + tail.data, 900)
                    if trace_reads:
                        polling.append(dict(read_ms=read_times, sleep_ms=sleep_ms))
                    return elapsed
                before = time.monotonic()
                time.sleep(.001)
                if trace_reads:
                    sleep_ms += (time.monotonic() - before) * 1000

        grid_ms = observe(start, False)
        print(f"All 100 cells after {grid_ms:.1f}ms", flush=True)
        window.set_input_focus(X.RevertToParent, X.CurrentTime)
        conn.sync()
        def dispatch(key):
            time.sleep(.04)
            if conn.get_input_focus().focus != window:
                raise RuntimeError("grid lost focus, refusing input")
            t0 = time.monotonic()
            xtest.fake_input(conn, X.KeyPress, key)
            xtest.fake_input(conn, X.KeyRelease, key)
            conn.flush()
            return t0

        def press(key, purple, single=False):
            return observe(dispatch(key), purple, single)

        if event_driven:
            observer = subprocess.Popen(["target/release/examples/ci_observer",
                                         str(window.id), str(process.pid)], stdout=subprocess.PIPE)

            def expect(message):
                if not select.select([observer.stdout], [], [], 30)[0]:
                    raise TimeoutError("no response from XDamage observer")
                if observer.stdout.readline().strip() != message:
                    raise RuntimeError("unexpected XDamage observer response")

            expect(b"ready")
            keys, changing = [], []
            advance = conn.keysym_to_keycode(XK.string_to_keysym("n"))
            for i in range(40):
                t0 = dispatch(code if i < 20 else advance)
                expect(str(i+1).encode())
                elapsed = (time.monotonic() - t0) * 1000
                (keys if i < 20 else changing).append(elapsed)
                # Revalidate the full image and glyphs using the legacy reader.
                observe(t0, i % 2 == 0)
            if observer.wait(timeout=5) != 0:
                raise RuntimeError("XDamage observer failed")
        else:
            keys = [observe(dispatch(code), i % 2 == 0, trace_reads=True) for i in range(20)]
        row = dict(mapped_ms=mapped_ms, grid_ms=grid_ms, keys_ms=keys)
        if event_driven:
            row["changing_ms"] = changing
        else:
            row["polling"] = polling
        if check_effects:
            # Keep all extra samples separate from the original 60 Return events.
            space = conn.keysym_to_keycode(XK.string_to_keysym("space"))
            row["first_rounded_ms"] = press(space, True)
            corner = window.get_image(54, 55, 1, 1, X.ZPixmap, 0xffffffff).data
            if min(corner[:3]) < 225:
                raise RuntimeError("rounded corner did not reveal the background")
            row["flat_again_ms"] = press(code, False)
            corner = window.get_image(54, 55, 1, 1, X.ZPixmap, 0xffffffff).data
            if corner[2] > 30:
                raise RuntimeError("square corner was not restored")
            single = conn.keysym_to_keycode(XK.string_to_keysym("s"))
            row["single_cell_ms"] = press(single, False, True)
            row["restore_cell_ms"] = press(single, False)
            # A cached layer needs the full renderer even when rounded cells
            # are supported by the raster path. Confirm both paths in the log.
            layer_start = dispatch(conn.keysym_to_keycode(XK.string_to_keysym("g")))
            row["cached_content_visible_ms"] = observe(layer_start, True)
            # The new content can be painted directly before the cache is ready.
            # Wait for the actual wgpu submission and recheck the visible content.
            while b"path=render " not in os.pread(trace.fileno(), 1 << 20, 0):
                check(layer_start, "first wgpu layer presentation")
                time.sleep(.002)
            row["first_cached_layer_ms"] = observe(layer_start, True)
            row["after_cached_layer_ms"] = press(code, False)
            time.sleep(.04)
            trace.seek(0)
            log = trace.read()
            sizes = [int(n) for n in re.findall(r"jian-present .*?path=x11 .*?bytes=(\d+)", log)]
            if sizes:
                row["shm"] = "transport=shm" in log
                row["reused_frames"] = log.count("reused=true")
                partial = [n for n in sizes if 0 < n <= 72 * 44 * 4]
                row["partial_upload_bytes"] = partial
                if len(partial) < 2:
                    raise RuntimeError("expected two single-cell pixmap updates")
                if "fallback=Some" not in log or "path=render" not in log:
                    raise RuntimeError("cached layer did not activate wgpu")
        return row
    finally:
        if observer is not None and observer.poll() is None:
            observer.kill()
            observer.wait()
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=4)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        trace.seek(0)
        print(trace.read(), flush=True)
        trace.close()
        conn.close()


def main():
    if not hosted(os.environ):
        raise SystemExit("Only available on a private hosted Xvfb display")
    result = dict(sha=os.environ["GITHUB_SHA"], backend="X11 / Xvfb, native raster when available, Mesa Vulkan for effects",
                  unit="ms", method="process launch to mapped X window and all 100 cell backgrounds; "
                  "XTest Return to changed backgrounds including XGetImage overhead",
                  trials=[])
    path = Path("window-perf.json")
    for index in range(3):
        row = trial("target/release/examples/ci_window", check_effects=True)
        result["trials"].append(row)
        path.write_text(json.dumps(result, indent=2))
    trials = result["trials"]
    result["summary"] = {
        "window_mapped_ms": quantiles([t["mapped_ms"] for t in trials]),
        "grid_visible_ms": quantiles([t["grid_ms"] for t in trials]),
        "key_to_grid_ms": quantiles([ms for t in trials for ms in t["keys_ms"]]),
    }
    result["summary"]["cache_content_ms"] = quantiles([t["cached_content_visible_ms"] for t in trials])
    result["summary"]["gpu_handoff_ms"] = quantiles([t["first_cached_layer_ms"] for t in trials])
    # Save the legacy measurement first. Separate processes prevent a
    # polling reader and a damage observer from perturbing one another.
    path.write_text(json.dumps(result, indent=2))
    event_trials = [trial("target/release/examples/ci_window", False, True) for _ in range(3)]
    result["event_trials"] = event_trials
    result["event_method"] = ("XTest Return through XDamage, 900x560 SHM readback, "
                              "100 color checks and controller notification. Labels rechecked separately.")
    result["summary"]["event_key_to_grid_ms"] = quantiles(
        [v for t in event_trials for v in t["keys_ms"]])
    result["summary"]["changing_key_to_grid_ms"] = quantiles(
        [v for t in event_trials for v in t["changing_ms"]])
    result["targets"] = {
        "first_grid_under_350ms": trials[0]["grid_ms"] < 350,
        "all_grids_under_350ms": max(t["grid_ms"] for t in trials + event_trials) < 350,
    }
    for source, samples in [
        ("key_to_grid_ms", [v for t in trials for v in t["keys_ms"]]),
        ("event_key_to_grid_ms", [v for t in event_trials for v in t["keys_ms"]]),
        ("changing_key_to_grid_ms", [v for t in event_trials for v in t["changing_ms"]]),
    ]:
        if len(samples) != 60:
            raise RuntimeError(f"incomplete sample set for {source}")
        for q, limit in ((50, 3), (95, 5)):
            result["targets"][f"{source}_p{q}_under_{limit}ms"] = sorted(samples)[math.ceil(q*len(samples)/100)-1] < limit
    result["changing_method"] = "20 further presses per event trial. All 100 labels advance on every press."
    path.write_text(json.dumps(result, indent=2))
    print(result["summary"])
    print(result["targets"])
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print("### Xvfb / desktop rendering (3 launches and 60 Returns per reader)\n", file=out)
        print("Metric (ms) | P50 | P95\n---|---:|---:", file=out)
        for name, metrics in result["summary"].items():
            print(f"{name} | {metrics['p50']} | {metrics['p95']}", file=out)
        print(f"\nFirst launch to full grid: {trials[0]['grid_ms']:.3f} ms.", file=out)
        for name, met in result["targets"].items():
            print(f"- {name}: {'pass' if met else 'miss'}", file=out)
        print(f"\nSeparate transition to rounded cells: {trials[-1]['first_rounded_ms']:.3f} ms."
              f" Back to flat cells: {trials[-1]['flat_again_ms']:.3f} ms.", file=out)
        print(f"\nSingle cell: {trials[-1]['single_cell_ms']:.3f} ms. "
              f"Cache request to visible content: {trials[-1]['cached_content_visible_ms']:.3f} ms. "
              f"First cached layer: {trials[-1]['first_cached_layer_ms']:.3f} ms.", file=out)
        print("\nIncludes X11 readback. Not a physical display latency measurement.", file=out)


if __name__ == "__main__":
    main()
