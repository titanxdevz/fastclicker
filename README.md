# FastClicker

A fast, precise **fixed-position auto clicker for Windows** — written in Rust with a clean
desktop GUI.

Set a target spot in your game, pick a click speed, hit **Start** (or press **F6**), and
FastClicker sends left clicks to that exact screen position with millisecond timing.

<p>
  <img src="docs/screenshot-idle.png" alt="FastClicker idle" width="380" />
  &nbsp;&nbsp;
  <img src="docs/screenshot-running.png" alt="FastClicker running" width="380" />
</p>

---

## Features

- **Fixed target position** — clicks always go to the chosen screen coordinates, and the
  cursor snaps back to the target on every click.
- **1 – 500 CPS**, default **30 CPS** — set it with a logarithmic slider, a numeric field,
  `-` / `+` buttons, quick presets (10 · 20 · 30 · 50 · 100 · 200), or the `F9` / `F10`
  hotkeys while running.
- **Accurate timing** — Win32 `SendInput` + a hybrid timer (coarse sleep → short sleep →
  busy-spin) with 1 ms system timer resolution. Measured rate matches the requested CPS
  (verified: 20 CPS → 38 clicks in 1.9 s, 16 CPS → 17 clicks in 1.0 s).
- **Global hotkeys** — `F5`–`F10` are registered with Windows, so they work even while the
  game window has focus.
- **Live stats** — clicks sent, elapsed time, and the measured actual CPS.
- **Target picker** — press `F5` over the spot, or click **Pick target (3 s)** and move the
  cursor to the target during the countdown.
- **Always on top** — keep the control window above the game.
- **Emergency stop** — `F7` or the **Emergency stop** button stops clicking immediately;
  a click is always sent as a complete down + up pair, so the mouse button never sticks.
- **Tiny footprint** — one `.exe`, no installer, no runtime, no external crates for the
  click engine. GUI uses `eframe`/`egui`.

## Download & Run

1. Download the latest **`fastclicker.exe`** from the
   [**Releases page**](https://github.com/titanxdevz/fastclicker/releases).
2. Double-click it. That's it — no installation needed (Windows 10/11, 64-bit).

> If hotkeys or clicks don't reach a game, right-click `fastclicker.exe` →
> **Run as administrator** (elevated games ignore input from non-elevated processes).

## Quick Start

1. Launch `fastclicker.exe`.
2. Set the target:
   - hover the spot in your game and press **`F5`**, **or**
   - click **Pick target (3 s)** in the TARGET card and move the cursor to the spot within
     3 seconds (the status line shows the countdown).
3. Choose a speed in the SPEED card (or use `F9` slower / `F10` faster).
4. Press **`F6`** or click **Start clicking**.
5. Stop with **`F7`** (emergency stop) or `F6` again. Quit with **`F8`**.

## GUI Overview

| Section | What it does |
| --- | --- |
| **Status pill** | `STOPPED` / `RUNNING`, with a pulsing green dot while clicking |
| **Stats** | `CLICKS` (this session), `ELAPSED`, `ACTUAL CPS` (measured live) |
| **Start / Stop** | Big primary button — green to start, red to stop (`F6`) |
| **Emergency stop · Reset stats** | Instant stop (`F7`) · clear session counters while stopped |
| **Speed** | Slider, numeric field, `-`/`+` (±1 CPS), presets, ms-between-clicks readout |
| **Target** | Current target coordinates, **Pick target (3 s)** / **Cancel**, hint or warning |
| **Always on top** | Keeps the window above the game |
| **Hotkeys** | Lists all global hotkeys and warns if any could not be registered |

## Hotkeys (global)

| Key | Action |
| --- | --- |
| `F5` | Set target at the current cursor position |
| `F6` | Start / stop clicking (captures the cursor position as target if none is set) |
| `F7` | Emergency stop |
| `F8` | Quit |
| `F9` | Slower (× 0.8) |
| `F10` | Faster (× 1.25) |

Hotkeys are registered with `MOD_NOREPEAT`, so holding a key does not repeat the action.
If another application already owns a hotkey, FastClicker shows a warning in the HOTKEYS
card and keeps working with the rest.

## Build from Source

Prerequisites: [Rust](https://rustup.rs) (recent stable; tested with `rustc 1.100`) and a
Windows MSVC toolchain.

```powershell
git clone https://github.com/titanxdevz/fastclicker.git
cd fastclicker
cargo build --release
# -> target\release\fastclicker.exe
```

Run the built binary directly:

```powershell
.\target\release\fastclicker.exe
```

Release profile uses `opt-level = 3`, fat LTO, one codegen unit and symbol stripping for a
small, fast single executable (~6 MB).

## How It Works

- **Click injection** (`src/clicker.rs`)
  - Moves the cursor to the fixed target with `SetCursorPos`, then injects a left-button
    down + up pair through `SendInput`.
  - Clicking happens on a dedicated worker thread that parks when stopped and is woken on
    start, so the GUI stays responsive.
  - Timing loop: `timeBeginPeriod(1)` requests 1 ms timer resolution; the worker sleeps in
    ≤5 ms chunks, then sleeps until 2 ms before the deadline, then busy-spins the last
    ~2 ms. This keeps intervals accurate from 1 CPS up to the 500 CPS cap.
- **Global hotkeys** — a dedicated thread calls `RegisterHotKey` for `F5`–`F10` and runs a
  Win32 message loop, updating the shared state atomically and waking the GUI to repaint.
- **Shared state** (`Shared`) — lock-free atomics for running flag, speed, target
  coordinates, click counter and quit flag, shared between GUI, worker and hotkey thread.
- **GUI** (`src/main.rs`) — `egui`/`eframe` app (glow renderer). Uses Segoe UI / Segoe UI
  Semibold / Consolas from `C:\Windows\Fonts` with the default egui fonts as fallback, a
  custom dark theme, and a centered 420×880 window. Labels are non-selectable so stray
  clicks landing on the window never start a text selection.

## Project Structure

```
fastclicker/
├─ Cargo.toml            # crate metadata + eframe dependency (glow + default fonts)
├─ Cargo.lock
├─ LICENSE               # MIT
├─ README.md
├─ docs/
│  ├─ screenshot-idle.png
│  └─ screenshot-running.png
└─ src/
   ├─ main.rs            # GUI: app state, layout, widgets, fonts, theme, main()
   └─ clicker.rs         # engine: Win32 FFI, worker timer, target, global hotkeys
```

## Troubleshooting

| Problem | Fix |
| --- | --- |
| Hotkeys don't respond inside the game | Run `fastclicker.exe` **as administrator** (games running elevated block input/hotkeys from normal processes). |
| A hotkey does nothing in the GUI | Another app owns it — the HOTKEYS card lists any keys that failed to register. |
| Clicks land somewhere else | The game may confine/override the cursor; keep the target inside the game area and don't move the mouse while clicking. |
| Window shows a scrollbar | The window was resized smaller than its content — resize it taller (minimum 380×600). |
| High CPU at very high CPS | Expected — the last ~2 ms of every interval are a busy-spin for accuracy (noticeable above ~100 CPS). |

## Notes & Disclaimer

- Speed is capped at 1–500 CPS.
- Use in online games with anti-cheat systems may result in your account being banned.
  Use at your own risk; offline/single-player use is recommended.
- Windows 10/11 only (uses Win32 `SendInput`, `RegisterHotKey`, `GetDpiForSystem`).

## License

[MIT](LICENSE)
