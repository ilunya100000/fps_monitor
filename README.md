# Pulse Monitor

A lightweight Windows 10/11 x64 game overlay written in Rust. Pulse follows the foreground application or locks onto a process. It draws a click-through GDI window and reads PresentMon data without injecting code into the game.

[Downloads](https://github.com/ilunya100000/fps_monitor/releases) · [Full](https://github.com/ilunya100000/fps_monitor/tree/full) · [Lite](https://github.com/ilunya100000/fps_monitor/tree/lite) · [Руководство](README.txt)

## Moving and styling the overlay

Press **Ctrl + Alt + F7** and drag the overlay to any monitor. A bright line marks edit mode. With the control panel focused, use arrow keys for one-pixel adjustments or hold Shift for ten pixels. Press Enter in the panel or repeat the shortcut to lock the overlay and restore click-through. Manual placement uses saved desktop coordinates. F9 with Ctrl + Alt returns to the six anchors.

The right column offers four palettes, adjustable type from 14 to 28 px, two row densities, visibility from 40 to 100 percent, a graph toggle and a layout reset. Toggle the dark background to keep outlined text over the game. The background temporarily returns while positioning. Colored dots on the left mark selected metrics. Each edition keeps separate 0.4 settings.

## Choosing an edition

| Feature | Full | Lite |
| --- | --- | --- |
| FPS, frame interval, 5-second min / average / max and 1% low | Yes | Yes |
| Used and total physical RAM, optional graph, CSV | Yes | Yes |
| GPU load, temperature, clock, voltage, VRAM, power and fan speed | Yes | — |
| CPU load, temperature, clock and package power | Yes | — |
| Requires sensor helper and .NET Framework 4.8 | Yes | No |

Run one executable. Use borderless windowed mode, select metrics on the dashboard and minimize it during play. Click the position button to cycle through six anchors. The interface is in Russian. Full shows up to four color-coded rows. Lite shows two. The average follows the FPS card, voltage follows GPU clock, and total RAM follows used RAM. Unsupported readings display a dash. Hardware support varies. The Windows compositor may use GPU memory.

| Shortcut | Action |
| --- | --- |
| Ctrl + Alt + F7 | Toggle placement mode |
| Ctrl + Alt + F8 | Toggle the overlay |
| Ctrl + Alt + F9 | Change position |
| Ctrl + Alt + F10 | Pin or release the current process |
| Ctrl + Alt + F11 | Start or stop a CSV log |

Data and logs are under `%LOCALAPPDATA%\PulseMonitor`. The overlay reports application Present calls, which can differ from frames displayed. Current FPS uses the last second of available data, falling back to the five-second window for sparse events. 1% low uses the mean interval of the slowest 1% over five seconds and requires 100 samples. The graph covers about a minute. The extra 0.3 overlay fields do not change the original CSV columns.

## Build

Install stable Rust and the Visual Studio C++ build tools on Windows x64. From master or full run:

```sh
cargo test --locked
cargo build --release --locked
cargo build --release --locked --features lite
```

Each build writes target/release/Pulse.exe. Copy it before building the next edition. The lite branch defaults to Lite. To rebuild the bundled Full helper in a .NET Framework developer prompt:

```bat
csc /optimize+ /platform:x64 /r:lib\LibreHardwareMonitorLib.dll /out:lib\Sensors.exe src\Sensors.cs
```

## History

* 0.4.0 introduces the two-column dashboard, free positioning, transparent mode and four palettes.
* 0.3.1 detects ETW access denial and offers an optional Windows UAC relaunch. Use «Сменить процесс» to cycle through processes emitting frames, then Ctrl + Alt + F10 to resume foreground tracking. Check %LOCALAPPDATA%\PulseMonitor\frames.err before restarting.

* 0.3.0 groups metrics into aligned FPS, GPU, CPU and RAM rows with compact units and optional graph.
* 0.2.0 introduced Lite, bounded capture queues and a compiled sensor helper.
* 0.1.0 introduced the overlay, process selection and CSV logging.

## Dependencies and limitations

Pulse sources are MIT licensed. The included [PresentMon 2.6.1](https://github.com/GameTechDev/PresentMon/releases/tag/v2.6.1) uses the MIT license (PM.txt). Full bundles unmodified libraries from [LibreHardwareMonitor 0.9.6](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/tree/v0.9.6) under MPL 2.0 (MPL.txt) and their respective third-party licenses. Builds are unsigned. Cross-compilation and calculation tests do not establish sensor accuracy, game compatibility or resource consumption on a particular PC.
