#!/usr/bin/env python3
"""DPI scaling qualification probe (M02.9 P1 record).

For each requested Windows scaling (100/125/150/200%), sets the
per-user AppliedDPI registry value, broadcasts the settings change,
launches the app fresh, and records: effective devicePixelRatio,
canvas backing-buffer vs CSS size, pointer-draw alignment (screenshot
pixel bbox vs requested client rect), and native Save-dialog
discovery/cancel under PID-scoped UIA. The original registry value is
always restored.

Honesty rules: if the effective DPR does not follow the registry
value (Windows may require sign-out for session DPI to change), the
scale is recorded BLOCKED — never PASS. A5 is never attributed to DPI
from this probe alone; DPI findings here are recorded independently.
No application code is modified by this probe.
"""

import ctypes
import datetime
import json
import pathlib
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import native_runtime_qualification as nh  # noqa: E402

SCALES = [100, 125, 150, 200]
REPO = nh.REPO


def read_applied_dpi():
    import winreg

    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Control Panel\Desktop\WindowMetrics") as k:
        v, _ = winreg.QueryValueEx(k, "AppliedDPI")
        return int(v)


def set_applied_dpi(value):
    import winreg

    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Control Panel\Desktop\WindowMetrics", 0,
                        winreg.KEY_SET_VALUE) as k:
        winreg.SetValueEx(k, "AppliedDPI", 0, winreg.REG_DWORD, int(value))
    # Broadcast WM_SETTINGCHANGE ("WindowMetrics") so new windows re-read.
    result = ctypes.c_ulong(0)
    ctypes.windll.user32.SendMessageTimeoutW(
        0xFFFF, 0x001A, 0, ctypes.c_wchar_p("WindowMetrics"), 2, 5000, ctypes.byref(result))


def measure(h, scale):
    wd = h.wd
    result = {"requested_scale": scale}
    h.boot()
    env = nh.collect_environment(wd)
    result["environment"] = env
    wv = env.get("webview") or {}
    result["dpr"] = wv.get("devicePixelRatio")
    result["backing_ratio"] = (
        round(wv["canvas_backing_width"] / wv["canvas_css_width"], 4)
        if wv.get("canvas_css_width") else None)
    # Pointer alignment (DPI-relevant property): a rect drawn by client
    # (CSS px) drag must measure W*zoom == requested CSS width and
    # H*zoom == requested CSS height in the inspector (doc units). This
    # is position-independent (pan unknown) and robust to the synthetic
    # pointer-stream losses the main harness already retries for; one
    # redraw is allowed and recorded. Screenshot centroid is kept as
    # informational evidence only.
    rect = wd.execute(nh.JS_CANVAS_RECT)
    x1 = rect["x"] + rect["w"] * 0.30
    y1 = rect["y"] + rect["h"] * 0.30
    x2 = x1 + 160
    y2 = y1 + 100

    def draw_and_measure():
        h.click_label("Rectangle Tool")
        seq = [
            {"type": "pointerMove", "duration": 0, "x": x1, "y": y1},
            {"type": "pointerDown", "button": 0},
            {"type": "pointerMove", "duration": 120, "x": x2, "y": y2},
            {"type": "pointerUp", "button": 0},
        ]
        wd.actions(seq)
        time.sleep(1.0)
        vals = wd.execute("""return (() => {
          const get = (label) => {
            const inp = document.querySelector(`input[aria-label="${label}"]`);
            return inp ? parseFloat(inp.value) : null;
          };
          const zoomText = [...document.querySelectorAll('*')]
            .map(e => e.textContent).find(t => t && /^\\d+%$/.test(t.trim()));
          return {w: get('W'), h: get('H'), x: get('X'), y: get('Y'),
                  zoom_pct: zoomText ? parseInt(zoomText, 10) : null};
        })()""")
        return vals

    vals = draw_and_measure()
    result["draw_attempts"] = 1
    zoom = (vals or {}).get("zoom_pct") or 100
    size_err = None
    if vals and vals.get("w") is not None and vals.get("h") is not None:
        size_err = max(abs(vals["w"] * zoom / 100 - 160), abs(vals["h"] * zoom / 100 - 100))
    if size_err is None or size_err > 3:
        vals2 = draw_and_measure()
        result["draw_attempts"] = 2
        if vals2 and vals2.get("w") is not None:
            zoom = vals2.get("zoom_pct") or zoom
            err2 = max(abs(vals2["w"] * zoom / 100 - 160), abs(vals2["h"] * zoom / 100 - 100))
            if size_err is None or err2 < size_err:
                vals, size_err = vals2, err2
    result["inspector_size"] = vals
    result["size_error_css_px"] = round(size_err, 1) if size_err is not None else None
    time.sleep(0.5)
    shot = nh.ISO / f"dpi-scale-{scale}.png"
    wd.screenshot(str(shot))
    result["screenshot"] = str(shot)
    try:
        from PIL import Image

        im = Image.open(shot).convert("RGB")
        px = im.load()
        xs, ys = [], []
        step = 2
        # Restrict to the canvas ROI (physical px, inset past rulers/
        # guides): blue guide lines elsewhere in the window otherwise
        # dominate the bbox (diagnosed: identical 877px error at all
        # scales before this fix).
        dpr0 = result["dpr"] or 1.0
        roi_x0 = int(rect["x"] * dpr0) + 24
        roi_y0 = int(rect["y"] * dpr0) + 24
        roi_x1 = int((rect["x"] + rect["w"]) * dpr0) - 24
        roi_y1 = int((rect["y"] + rect["h"]) * dpr0) - 24
        for yy in range(max(0, roi_y0), min(im.height, roi_y1), step):
            for xx in range(max(0, roi_x0), min(im.width, roi_x1), step):
                r, g, b = px[xx, yy]
                if b > 180 and b > r + 60 and g > r + 20:
                    xs.append(xx)
                    ys.append(yy)
        if xs:
            # Robust alignment: fill-centroid vs expected rect center.
            # (BBox extremes are dominated by outlier blue guide/UI
            # pixels — diagnosed: identical 877px errors at all scales
            # with the naive bbox.) Spans recorded via percentiles.
            dpr = result["dpr"] or 1.0
            xs_sorted = sorted(xs)
            ys_sorted = sorted(ys)
            n = len(xs_sorted)
            cx = sum(xs) / n
            cy = sum(ys) / n
            exp_cx = (x1 + x2) / 2 * dpr
            exp_cy = (y1 + y2) / 2 * dpr
            result["alignment_center_error_px"] = round(max(abs(cx - exp_cx), abs(cy - exp_cy)), 1)
            result["alignment_max_error_px"] = result["alignment_center_error_px"]
            result["span_x_px"] = round(xs_sorted[int(n * 0.95)] - xs_sorted[int(n * 0.05)], 1)
            result["span_y_px"] = round(ys_sorted[int(n * 0.95)] - ys_sorted[int(n * 0.05)], 1)
            result["expected_span_px"] = [round((x2 - x1) * dpr, 1), round((y2 - y1) * dpr, 1)]
        else:
            result["alignment_error_px"] = None
    except Exception as e:
        result["alignment_error"] = repr(e)[:300]
    # Native dialog interaction at this scale (discovery + cancel only).
    wd.execute("""const c = document.querySelector('canvas[aria-label="Editor canvas"]');
      if (c) c.focus({preventScroll: true});""")
    wd.key_actions([("down", "\uE009"), ("down", "\uE008"), ("press", "s"),
                    ("up", "\uE008"), ("up", "\uE009")])
    q = h.uia_dialog("query", timeout=12, expected_title="Save Vekta File")
    result["dialog_query"] = q
    if q.get("found"):
        c = h.uia_dialog("cancel", timeout=12, expected_title="Save Vekta File")
        result["dialog_cancel"] = c
    expected_dpr = scale / 100
    dpr = result["dpr"]
    if dpr is None or abs(dpr - expected_dpr) > 0.01:
        result["verdict"] = "BLOCKED"
        result["reason"] = f"effective DPR {dpr} != requested {expected_dpr} (session scaling may require sign-out)"
    elif result.get("size_error_css_px") is None:
        result["verdict"] = "BLOCKED"
        result["reason"] = "inspector W/H unreadable after draw attempts"
    elif result["size_error_css_px"] > 3 or not q.get("found"):
        result["verdict"] = "FAIL"
        result["reason"] = "pointer size alignment or dialog discovery failed at achieved DPR"
    else:
        result["verdict"] = "PASS"
    return result


def main():
    binary = str(REPO / "target" / "release" / "vekta-desktop.exe")
    h = nh.Harness(binary)
    pre = h.app_pids()
    if pre:
        print(f"BLOCKED: foreign vekta-desktop instances running {sorted(pre)}")
        return 2
    h.initial_app_pids = set(pre)
    nh.ISO = nh.BASE_ISO / "runs" / ("dpi-probe-" + datetime.datetime.now().strftime("%Y%m%dT%H%M%S"))
    nh.DOCS_DIR = nh.ISO / "docs"
    nh.ISO.mkdir(parents=True, exist_ok=True)
    nh.DOCS_DIR.mkdir(parents=True, exist_ok=True)
    original = read_applied_dpi()
    print(f"original AppliedDPI={original} ({round(original / 96 * 100)}%)")
    results = []
    try:
        if not h.wd.start_driver():
            print("INFRA: driver failed to start")
            return 2
        for scale in SCALES:
            set_applied_dpi(round(96 * scale / 100))
            time.sleep(3)
            try:
                r = measure(h, scale)
            except Exception as e:
                r = {"requested_scale": scale, "verdict": "BLOCKED", "reason": repr(e)[:300]}
            print(f"scale={scale}% verdict={r['verdict']} dpr={r.get('dpr')} "
                  f"align={r.get('alignment_max_error_px')} reason={r.get('reason', '')}", flush=True)
            results.append(r)
            try:
                h.kill_app()
            except Exception:
                pass
            time.sleep(1)
    finally:
        set_applied_dpi(original)
        try:
            h.wd.stop_driver()
        except Exception:
            pass
        print(f"restored AppliedDPI={read_applied_dpi()} (was {original})")
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    out = {
        "probe": "dpi-scaling",
        "created_at": datetime.datetime.now(datetime.timezone.utc).astimezone().isoformat(timespec="seconds"),
        "original_applied_dpi": original,
        "results": results,
        "notes": [
            "DPR expectations assume PerMonitorV2 awareness (tao runtime; app manifest declares none).",
            "BLOCKED means session scaling did not follow the registry value (likely requires sign-out); not an app pass.",
            "Edge LLM startup messages are upstream WebView2 capability diagnostics; this probe does not suppress them.",
        ],
    }
    nh.EVIDENCE_DIR.mkdir(parents=True, exist_ok=True)
    path = nh.EVIDENCE_DIR / f"dpi-scaling-{stamp}.json"
    path.write_text(json.dumps(out, indent=2), encoding="utf-8")
    print(f"evidence={path}")
    verdicts = [r["verdict"] for r in results]
    if "FAIL" in verdicts:
        return 1
    if "BLOCKED" in verdicts:
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
