#!/usr/bin/env python3
"""Renderer resource-lifecycle memory protocol (native WebView2).

Measures process-tree memory across a fresh CPU-only startup
(separate app process), fresh GPU start, GPU<->CPU switching
(100 transitions = 50 full cycles), cancelled GPU
initializations, and idle CPU utilization, on the real Tauri
application via tauri-driver. For device-lifecycle counters the
app must be built with VITE_ENABLE_TEST_HOOKS=1 (test-only window
hook; production artifacts never set it); without the hook,
device counts are recorded as unavailable.
Writes JSON results to tests/native/renderer-lifecycle-results.json.

Metrics are sampled from Windows CIM (Win32_Process): working set
and private page count summed over the app process and its
msedgewebview2 descendant tree. GPU[PROCESS]MEMORY counters are
attempted via typeperf and recorded as unavailable when the
provider is absent. WASM linear-memory size is not exposed by the
engine and is recorded as unavailable (JS heap is recorded as a
lower-bound proxy only).

Acceptance is bounded retention / no sustained unexplained growth
across cycles, not immediate return to startup values (browser
allocator caches may retain memory legitimately).
"""

import importlib.util
import json
import pathlib
import statistics
import subprocess
import time

HARNESS_PATH = pathlib.Path(__file__).with_name("native_runtime_qualification.py")
spec = importlib.util.spec_from_file_location("harness", HARNESS_PATH)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

RESULTS_PATH = pathlib.Path(__file__).with_name("renderer-lifecycle-results.json")
TRANSITIONS = 100  # 50 complete GPU->CPU->GPU cycles


def ps_json(script):
    r = subprocess.run(
        ["powershell", "-NoProfile", "-Command", script],
        capture_output=True, text=True, timeout=120,
    )
    try:
        return json.loads(r.stdout.strip() or "null")
    except Exception:
        return None


def descendants(root_pid):
    data = ps_json(
        "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,"
        "WorkingSetSize,PrivatePageCount,KernelModeTime,UserModeTime,CommandLine | ConvertTo-Json -Compress"
    )
    if not data:
        return []
    if isinstance(data, dict):
        data = [data]
    by_parent = {}
    for p in data:
        by_parent.setdefault(int(p["ParentProcessId"]), []).append(p)
    out, stack = [], [root_pid]
    seen = set()
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for child in by_parent.get(pid, []):
            out.append(child)
            stack.append(int(child["ProcessId"]))
    return out


def app_root_pid(h):
    pids = h.app_pids()
    return pids[0] if pids else None


def sample_tree(h):
    root = app_root_pid(h)
    if not root:
        return None
    procs = descendants(root)
    # Include the root process itself.
    root_info = ps_json(
        "Get-CimInstance Win32_Process -Filter \"ProcessId=" + str(root) + "\" | "
        "Select-Object ProcessId,WorkingSetSize,PrivatePageCount,KernelModeTime,UserModeTime "
        "| ConvertTo-Json -Compress"
    )
    if root_info:
        procs = [root_info] + procs
    ws = sum(int(p.get("WorkingSetSize") or 0) for p in procs)
    # Win32_Process.PrivatePageCount is in bytes via CIM on this system
    # (verified: unscaled sums land in the plausible hundreds-of-MB range).
    priv = sum(int(p.get("PrivatePageCount") or 0) for p in procs)
    cpu_100ns = sum(
        int(p.get("KernelModeTime") or 0) + int(p.get("UserModeTime") or 0)
        for p in procs
    )
    gpu_procs = [p for p in procs if p.get("Name") == "msedgewebview2.exe"]
    return {
        "processes": len(procs),
        "working_set_bytes": ws,
        "private_bytes": priv,
        "cpu_time_100ns": cpu_100ns,
        "webview2_processes": len(gpu_procs),
        "webview2_working_set_bytes": sum(
            int(p.get("WorkingSetSize") or 0) for p in gpu_procs
        ),
    }


def gpu_process_pids(h):
    root = app_root_pid(h)
    if not root:
        return []
    return [
        int(p["ProcessId"])
        for p in descendants(root)
        if p.get("Name") == "msedgewebview2.exe"
        and "gpu-process" in (p.get("CommandLine") or "")
    ]


def gpu_memory_for_pids(pids):
    """Per-PID GPU Local/Shared usage via typeperf PDH counters."""
    if not pids:
        return {"available": False, "reason": "no gpu-process pid found"}
    try:
        r = subprocess.run(
            [
                "typeperf",
                r"\GPU Process Memory(*)\Local Usage",
                r"\GPU Process Memory(*)\Shared Usage",
                "-si",
                "1",
                "-sc",
                "1",
            ],
            capture_output=True,
            text=True,
            timeout=60,
        )
    except Exception as e:
        return {"available": False, "error": str(e)[:120]}
    lines = [l for l in r.stdout.splitlines() if l.startswith('"')]
    if len(lines) < 2:
        return {"available": False, "error": "no PDH rows"}
    import csv
    import io

    rows = list(csv.reader(io.StringIO("\n".join(lines))))
    header, last = rows[0], rows[-1]
    local = shared = 0
    for idx, col in enumerate(header):
        for pid in pids:
            if f"(pid_{pid}_" in col:
                try:
                    v = float(last[idx])
                except Exception:
                    continue
                if "Local Usage" in col:
                    local += v
                elif "Shared Usage" in col:
                    shared += v
    return {
        "available": True,
        "pids": pids,
        "local_bytes": int(local),
        "shared_bytes": int(shared),
    }


def device_counts(h):
    """Engine device-lifecycle counters via the test hook, if present."""
    try:
        raw = h.wd.execute(
            "return window.__vektaEngine ? window.__vektaEngine.gpu_device_lifecycle_counts() : null"
        )
    except Exception:
        return None
    if not raw:
        return None
    try:
        return json.loads(raw)
    except Exception:
        return None


def js_heap(h):
    try:
        v = h.wd.execute(
            "return performance.memory ? performance.memory.usedJSHeapSize : null"
        )
        return v
    except Exception:
        return None


def backend_label(h):
    try:
        txt = h.wd.execute(
            "return document.querySelector('header')?.innerText ?? ''"
        ) or ""
        if "vello_gpu" in txt:
            return "gpu"
        if "vello_cpu" in txt:
            return "cpu"
        return "unknown"
    except Exception:
        return "unknown"


def wait_backend(h, want, timeout=30):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if backend_label(h) == want:
            return True
        time.sleep(0.3)
    return False


def toggle_backend(h):
    h.wd.execute(
        """const b = [...document.querySelectorAll('header button')]
          .find(b => /vello_(gpu|cpu)/.test(b.textContent));
        if (b) b.click();"""
    )


def settled_sample(h, settle_s=6):
    time.sleep(settle_s)
    samples = []
    for _ in range(3):
        s = sample_tree(h)
        if s:
            s["js_heap_bytes"] = js_heap(h)
            s["backend"] = backend_label(h)
            samples.append(s)
        time.sleep(1)
    if not samples:
        return None
    gpu_mem = gpu_memory_for_pids(gpu_process_pids(h))
    devices = device_counts(h)
    backend = samples[-1]["backend"]
    live_matches = None
    if devices is not None:
        live_matches = devices["live"] == (1 if backend == "gpu" else 0)
    return {
        "backend": backend,
        "gpu_memory": gpu_mem,
        "devices": devices,
        "live_matches_backend": live_matches,
        "working_set_bytes": int(statistics.median(s["working_set_bytes"] for s in samples)),
        "private_bytes": int(statistics.median(s["private_bytes"] for s in samples)),
        "webview2_working_set_bytes": int(
            statistics.median(s["webview2_working_set_bytes"] for s in samples)
        ),
        "js_heap_bytes": samples[-1]["js_heap_bytes"],
        "processes": samples[-1]["processes"],
    }


def gpu_counter_probe():
    try:
        r = subprocess.run(
            ["typeperf", "-q", "GPU Process Memory"],
            capture_output=True, text=True, timeout=30,
        )
        ok = r.returncode == 0 and "GPU Process Memory" in r.stdout
        return {"available": bool(ok)}
    except Exception as e:
        return {"available": False, "error": str(e)[:120]}


def main():
    binary = mod.REPO / "target/release/vekta-desktop.exe"
    h = mod.Harness(binary)
    h.initial_doc_dirs = h.doc_dirs()
    results = {"binary": str(binary), "phases": {}}
    if not h.wd.start_driver():
        print("driver start FAILED")
        return 1
    try:
        # Fresh CPU-only startup in a separate app process: new session,
        # navigate with ?renderer=cpu as soon as the app page responds
        # (page counters reset on reload; created must stay 0).
        h.boot()
        h.kill_app()
        h.wd.new_session()
        nav_deadline = time.time() + 30
        while time.time() < nav_deadline:
            try:
                href = h.wd.execute("return location.href") or ""
            except Exception:
                href = ""
            if "tauri" in href:
                h.wd.execute("location.search = '?renderer=cpu'; return true")
                break
            time.sleep(0.3)

        def cpu_booted():
            try:
                body = h.wd.execute("return document.body.innerText.slice(0,400)") or ""
            except Exception:
                return None
            if "Recover unsaved work" in body:
                return "dialog"
            try:
                if h.wd.execute(mod.JS_EDITOR_READY):
                    return "editor"
            except Exception:
                pass
            return None

        state = mod.wait_until(cpu_booted, timeout=60, interval=0.7, desc="cpu boot")
        if state == "dialog":
            h.click_label("Discard recovery") or h.click_label("Discard")
        h.wait_editor(timeout=60)
        assert wait_backend(h, "cpu", timeout=30), "fresh CPU startup did not reach CPU backend"
        results["phases"]["fresh_cpu"] = settled_sample(h)
        print("fresh_cpu:", results["phases"]["fresh_cpu"], flush=True)

        h.kill_app()
        h.boot()
        rect = h.wd.execute(mod.JS_CANVAS_RECT)
        h.click_label("Rectangle Tool")
        h.draw_rect(rect, rect["x"] + rect["w"] * 0.3, rect["y"] + rect["h"] * 0.3, w=120, h=90)
        time.sleep(1)
        results["phases"]["fresh_gpu"] = settled_sample(h)
        print("fresh_gpu:", results["phases"]["fresh_gpu"], flush=True)

        toggle_backend(h)
        assert wait_backend(h, "cpu"), "switch to CPU failed"
        results["phases"]["gpu_to_cpu"] = settled_sample(h)
        print("gpu_to_cpu:", results["phases"]["gpu_to_cpu"], flush=True)

        toggle_backend(h)
        assert wait_backend(h, "gpu"), "switch back to GPU failed"
        results["phases"]["cpu_to_gpu"] = settled_sample(h)
        print("cpu_to_gpu:", results["phases"]["cpu_to_gpu"], flush=True)

        cycles = []
        for i in range(TRANSITIONS):
            target = "cpu" if i % 2 == 0 else "gpu"
            toggle_backend(h)
            ok = wait_backend(h, target, timeout=15)
            time.sleep(0.7)
            s = sample_tree(h)
            cycles.append(
                {
                    "cycle": i + 1,
                    "target": target,
                    "reached": ok,
                    "working_set_bytes": s["working_set_bytes"] if s else None,
                    "private_bytes": s["private_bytes"] if s else None,
                }
            )
            if i % 10 == 9 or i == 0:
                print(f"cycle {i + 1}: target={target} reached={ok} ws={cycles[-1]['working_set_bytes']}", flush=True)
        results["cycles"] = cycles

        # Cancelled initializations: toggle toward GPU then immediately
        # back to CPU, ten times, without waiting for attach.
        for _ in range(10):
            toggle_backend(h)
            time.sleep(0.06)
            toggle_backend(h)
            time.sleep(0.25)
        results["phases"]["after_cancelled_inits"] = settled_sample(h)
        print("after_cancelled_inits:", results["phases"]["after_cancelled_inits"], flush=True)

        # Idle CPU over 10s.
        s0 = sample_tree(h)
        time.sleep(10)
        s1 = sample_tree(h)
        if s0 and s1:
            delta_s = (s1["cpu_time_100ns"] - s0["cpu_time_100ns"]) / 1e7
            cpus = ps_json("(Get-CimInstance Win32_Processor).NumberOfLogicalProcessors")
            results["idle"] = {
                "window_s": 10,
                "cpu_seconds": delta_s,
                "pct_of_one_core": round(delta_s / 10 * 100, 2),
                "logical_cpus": cpus,
            }
        print("idle:", results.get("idle"), flush=True)
        results["gpu_memory_counters"] = gpu_counter_probe()
        results["wasm_linear_memory"] = "unavailable (not exposed by engine)"
        results["devices_created_retired"] = (
            f"performed attaches≈{1 + TRANSITIONS + 10} (fresh + transitions + cancelled-init attempts); "
            "per-phase created/attached/destroyed/live counters recorded in each settled sample when the test hook is present"
        )

        # Growth analysis across cycles (settled working set).
        ws = [c["working_set_bytes"] for c in cycles if c["working_set_bytes"]]
        if len(ws) >= 10:
            head = statistics.median(ws[:5])
            tail = statistics.median(ws[-5:])
            n = len(ws)
            xs = list(range(n))
            mx = sum(xs) / n
            my = sum(ws) / n
            slope = sum((x - mx) * (y - my) for x, y in zip(xs, ws)) / sum(
                (x - mx) ** 2 for x in xs
            )
            results["growth"] = {
                "first5_median_bytes": int(head),
                "last5_median_bytes": int(tail),
                "delta_bytes": int(tail - head),
                "slope_bytes_per_cycle": slope,
            }
            print("growth:", results["growth"], flush=True)
    finally:
        try:
            h.kill_app()
        except Exception:
            pass
        try:
            h.wd.end_session()
            h.wd.stop_driver()
        except Exception:
            pass
        h.refresh_test_docs()
        for name in h.test_doc_dirs:
            d = h.rec_root / name
            if d.is_dir():
                mod.run(
                    [
                        "powershell",
                        "-NoProfile",
                        "-Command",
                        f"Remove-Item -LiteralPath '{d}' -Recurse -Force -ErrorAction SilentlyContinue",
                    ],
                    timeout=60,
                )
        meta = h.active_meta()
        if meta and meta.get("document_id") in h.test_doc_dirs:
            p = h.rec_root / "active.json"
            if p.exists():
                p.unlink()
    RESULTS_PATH.write_text(json.dumps(results, indent=2), encoding="utf-8")
    print("wrote", RESULTS_PATH)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
