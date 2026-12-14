# Windows native (Tauri WebDriver) qualification

Reproducible instructions for driving the real Vekta application
through tauri-driver + Microsoft Edge WebDriver (WebView2), as
executed for RLC-01 closure. Harness:
`tests/native/native_runtime_qualification.py` (Python 3 stdlib
only). Results: `tests/native/native-qualification-results.json`.

## Production binary construction requirement (mandatory)

Native qualification binaries **must** be produced with the canonical
Tauri production build (`pnpm tauri build`, which runs
`beforeBuildCommand`: release WASM + frontend build, and embeds
`frontendDist` assets). Plain `cargo build --release` is **not**
equivalent: it does not embed the frontend assets, so the WebView2
page falls back to the dev URL and fails with
`ERR_CONNECTION_REFUSED` (verified 2026-12-14 — this build-method
error, not application or harness failure, caused two inconclusive
probe boots). Before any qualification/probe run, verify the binary
embeds the current frontend (e.g. current `dist/assets/index-*.js`
chunk name present in the executable) and record its SHA-256 in the
evidence (the harness already does).

## Prerequisites

- Windows 10/11 with Microsoft Edge browser and the WebView2
  runtime installed.
- Rust (declared MSRV 1.100.1, `rustup` toolchain `stable` is
  acceptable when it matches), Node per `package.json`
  `engines` (`^20.19.0 || >=22.12.0`), pnpm via the pinned
  `packageManager` (use Corepack or the composite CI action).
- Python 3.11+ (harness uses stdlib only).

## 1. Install tauri-driver

```powershell
cargo install tauri-driver --locked        # verified: 2.2.0
Get-Command tauri-driver                   # $HOME\.cargo\bin\tauri-driver.exe
```

tauri-driver has no `--version` flag; confirm via
`$HOME\.cargo\.crates.toml`.

## 2. Install the matching Edge WebDriver

```powershell
cargo install --git https://github.com/chippers/msedgedriver-tool
& "$HOME\.cargo\bin\msedgedriver-tool.exe"   # downloads msedgedriver.exe to $HOME
Move-Item "$HOME\msedgedriver.exe" "$HOME\.cargo\bin\msedgedriver.exe" -Force
& "$HOME\.cargo\bin\msedgedriver.exe" --version
```

The Edge WebDriver major.minor.build.patch must match the
installed WebView2 runtime exactly (verified pair: both
158.0.4370.61). Check the runtime version at
`HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}` (`pv`).
Either put `msedgedriver.exe` on `PATH` or pass its explicit
path with `--native-driver` (the harness does the latter).

## 3. Build the application artifact (tauri-built binary required)

```powershell
pnpm install --frozen-lockfile
pnpm run wasm:build:release
pnpm build
pnpm tauri build --bundles nsis
(Get-FileHash target/release/vekta-desktop.exe -Algorithm SHA256).Hash
```

A plain `cargo build -p vekta-desktop --release` binary is **not**
usable for native qualification: without the `custom-protocol`
feature that `tauri build` enables, it loads the dev URL
(`http://localhost:1420/`) instead of the embedded frontend and
presents a blank page. Always qualify the tauri-built exe and
record its SHA-256 with the results.

## 4. Create a WebDriver session (capability details that matter)

Start the intermediary (the harness manages this lifecycle for
you; shown for manual reproduction):

```powershell
tauri-driver --native-driver "$HOME\.cargo\bin\msedgedriver.exe"
# intermediary: http://127.0.0.1:4444  native: http://127.0.0.1:4445
```

Create the session with W3C capabilities. The binary field is
named **`application`** (verified against tauri-driver 2.2.0
`server.rs` `map_capabilities`/`TauriOptions`); using `binary`,
the legacy `desiredCapabilities` form, or omitting
`browserName: "tauri"` makes the intermediary silently fall back
to a plain Edge session (`data:,` page, no app process):

```json
POST /session
{
  "capabilities": {
    "alwaysMatch": {
      "browserName": "tauri",
      "tauri:options": { "application": "E:\\vekta\\target\\release\\vekta-desktop.exe" }
    }
  }
}
```

Sanity checks after creation: a `vekta-desktop.exe` process
exists, and `location.href` is `http://tauri.localhost/`.

## 5. Run the harness

```powershell
python tests/native/native_runtime_qualification.py
# optional: --binary <path-to-exe>  --max-sustained <n>
```

The harness covers boot/recovery-dialog handling, drawing,
layer reorder (HTML5 DnD handlers), keyboard ownership,
inspector preview, native Save As/Open dialogs (UI Automation),
sustained editing past the persisted-history boundary, undo/redo
boundary crossing, failed checkpoint admission (ACL deny),
stale-generation/revision-mismatch IPC rejection, kill/restart
recovery equality, S13 planted-path authorization, PR4C degraded
recovery + retirement prompt, S05 extreme geometry on GPU, and
graceful dirty/clean shutdown. It writes results incrementally
to `tests/native/native-qualification-results.json`.

## 6. Isolation of test data

- The harness sets `LOCALAPPDATA`/`APPDATA` for the
  driver-spawned app process. WebView2 user data follows
  `LOCALAPPDATA`; Tauri's `app_data_dir()` does **not** honor
  `APPDATA` overrides (known-folder API), so recovery documents
  are isolated by **directory-diff tracking** under the real
  `%APPDATA%\app.vekta.desktop\recovery` root: only directories
  created during the run are deleted afterwards.
- **Caution:** booting with a pre-existing pending recovery
  shows the app's recovery dialog; the harness discards it via
  the app's own UI. Snapshot the real recovery directory first
  if the machine holds recovery data you care about.
- Test `.vekta` files go to a dedicated temp docs directory
  (`%TEMP%\opencode\vekta-native-iso\docs` by default).

## 7. Graceful shutdown protocol (dirty documents)

Closing the window (`WM_CLOSE`) on a dirty document does not
exit the process immediately — by design the close guard shows
"Save changes to …?" with **Save / Discard / Cancel**. Discard
retires the recovery document and exits cleanly; a clean saved
document exits directly on WM_CLOSE. Force-killing the process
is reserved for the harness's crash-interruption scenarios
(`taskkill /F /T`) and must not be the default teardown.

## 8. Bounded cleanup

The harness always (even on exceptions): flushes results to
disk, restores any ACL it applied (`icacls /remove:d`), deletes
the WebDriver session, and taskkills the tauri-driver process
tree. Manual equivalent:

```powershell
taskkill /IM vekta-desktop.exe /F /T
taskkill /IM tauri-driver.exe /F /T
taskkill /IM msedgedriver.exe /F /T
Get-Process vekta-desktop -ErrorAction SilentlyContinue   # expect none
```

All harness HTTP requests and subprocesses carry explicit
timeouts; no step waits unbounded.

## Troubleshooting (observed on this machine)

| Symptom                        | Cause                                                                               | Fix                                                                                                                                                               |
| ------------------------------ | ----------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `data:,` page, no app process  | `tauri:options` not converted (wrong field/form)                                    | Use W3C `alwaysMatch` with `tauri:options.application`                                                                                                            |
| Blank page at `localhost:1420` | Plain `cargo build` binary (no custom-protocol)                                     | Rebuild with `pnpm tauri build`                                                                                                                                   |
| Native dialog not found by UIA | Dialog is a nested `#32770` child; filename edit AutomationId is `1001`, not `1148` | Search descendants for `#32770`, then aid `1001` (harness script does this; Value/Invoke patterns may be unavailable — clipboard paste + ENTER fallback is wired) |
| Space does not engage pan      | Handler checks `e.code === "Space"`                                                 | Synthetic events must set `code`, dispatched on the canvas                                                                                                        |
| Layer drop does nothing        | Drop hint derives from `clientY`                                                    | Synthetic `DragEvent`s must carry `clientY` over the target row                                                                                                   |
| ACL deny blocks reads too      | `(OI)(CI)(W)` propagates to children                                                | Deny `(W)` on the directory only: temp creation fails, existing snapshot stays readable                                                                           |
