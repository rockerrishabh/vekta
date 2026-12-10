"""Run on a Windows QA account with Vekta closed: uv run --with selenium layer_baseline.py.

Set EDGE_DRIVER to a matching msedgedriver.exe or let Selenium Manager resolve it.
Use --physical to record a human drag with the same fixture and assertions.
"""
import argparse
import json
import os
from pathlib import Path

from selenium import webdriver
from selenium.webdriver import ActionChains
from selenium.webdriver.common.by import By
from selenium.webdriver.edge.service import Service
from selenium.webdriver.support.ui import WebDriverWait


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--physical", action="store_true")
    args = parser.parse_args()
    options = webdriver.EdgeOptions()
    options.use_webview = True
    options.binary_location = str(Path(os.environ["LOCALAPPDATA"]) / "Vekta/vekta-desktop.exe")
    with webdriver.Edge(service=Service(os.getenv("EDGE_DRIVER")), options=options) as app:
        wait = WebDriverWait(app, 20)
        canvas = wait.until(lambda d: d.find_element(By.CSS_SELECTOR, 'canvas[aria-label="Editor canvas"]'))
        if app.find_elements(By.CSS_SELECTOR, '[role="dialog"],[data-layer-id]'):
            raise RuntimeError("Use a clean QA session with an empty page")
        for tool, extent in [("Rectangle Tool", 85), ("Frame Tool", 125)]:
            app.find_element(By.CSS_SELECTOR, f'[aria-label="{tool}"]').click()
            ActionChains(app).move_to_element_with_offset(canvas, -extent, -extent).click_and_hold().move_by_offset(
                2 * extent, 2 * extent
            ).release().perform()
        rows = lambda: app.find_elements(By.CSS_SELECTOR, "[data-layer-name]")
        wait.until(lambda _: len(rows()) == 2)
        frame, rectangle = rows()
        assert [r.get_attribute("data-layer-name") for r in rows()] == ["Frame 1", "Rectangle 1"]
        app.execute_script("""
            window.baselineTrace = [];
            for (const type of ['pointerdown','pointermove','pointerup','pointercancel',
                                'dragstart','dragover','drop','dragend','click']) {
              document.addEventListener(type, e => {
                if (type === 'pointermove' && !e.buttons) return;
                const row = e.target.closest?.('[data-layer-name]');
                const control = e.target.closest?.('button,input');
                const trace = window.baselineTrace;
                if (trace.length >= 2048) trace.splice(1, 1);
                trace.push({type, row: row?.dataset.layerName, x: e.clientX, y: e.clientY,
                            control: control?.getAttribute('aria-label') || control?.textContent,
                            buttons: e.buttons, pointerType: e.pointerType});
              }, true);
            }
        """)
        header = app.find_element(By.TAG_NAME, "header")
        print("Before:", header.text, flush=True)
        if args.physical:
            input("Drag Rectangle 1 onto the TOP EDGE of Frame 1, then press Enter here. ")
        else:
            offset = 2 - int(frame.size["height"] / 2)
            ActionChains(app).move_to_element(rectangle).click_and_hold().pause(.25).move_by_offset(
                8, 0
            ).pause(.25).move_to_element_with_offset(frame, 0, offset).pause(.25).move_by_offset(
                1, 0
            ).pause(.25).release().perform()
        try:
            wait.until(lambda _: rows()[0].get_attribute("data-layer-name") == "Rectangle 1")
        finally:
            print(json.dumps({
                "physical": args.physical, "runtime": app.capabilities.get("browserVersion"),
                "scale": app.execute_script("return devicePixelRatio"), "toolbar": header.text,
                "events": app.execute_script("return window.baselineTrace"),
                "order": [r.get_attribute("data-layer-name") for r in rows()],
            }, indent=2))


if __name__ == "__main__":
    main()
