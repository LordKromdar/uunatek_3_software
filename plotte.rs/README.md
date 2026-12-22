# plotter-rs

Rust port of the PlotStudio pen-plotter controller (UUNA TEK / iDraw
DrawCore boards, GRBL 1.1 over USB serial). Structured around four
domain boundaries:

| Crate | Domain |
|---|---|
| `config` | Job settings (TOML) + machine caps parsed from GRBL `$$` |
| `svg2gcode` | SVG -> flattened polylines -> G-code (pure computation) |
| `grbl` | Serial connection actor: streaming, status, pause/stop, recovery |
| `cli` | `plotter-cli` front-end |
| `gui` | `plotter-gui` front-end (egui) |

Both front-ends talk to the plotter exclusively through the `grbl`
actor's `Command`/`Event` channels; no other code touches the serial
port.

## Build

    cargo build --release

Binaries: `target/release/plotter-cli` and `plotter-gui`.

## CLI

    plotter-cli ports
    plotter-cli settings --port /dev/ttyUSB0
    plotter-cli home --port /dev/ttyUSB0
    plotter-cli send --port /dev/ttyUSB0 "G92 X0 Y0"
    plotter-cli plot --port /dev/ttyUSB0 --svg art.svg [--config settings.toml] [--skip '#ffffff']
    plotter-cli gcode --svg art.svg --out plot.gcode

During `plot`, type `p` (pause), `r` (resume), `s` (stop), or press
Enter at a pen-change prompt.

## GUI

    plotter-gui

Open SVG -> Connect -> Plot. The connect
sequence reads `$$`, reports firmware feed/accel caps, homes if `$22=1`
(else sets the origin at the current carriage position). Before the
first layer and after the last, the pen moves to the configured start
position (a bed corner inset by the safety margin, see
`park_corner`/`safety_margin_mm`/`machine_width_mm`/`machine_height_mm`
in the settings TOML) and waits there so the pen can be loaded; the GUI
also prompts between color layers for pen swaps. Pause/Resume use
GRBL feed hold; Stop decelerates first, then soft-resets, lifts the
pen, and returns to the start position. The "Go to start position"
button moves the pen there on demand; raw `$H`/`$X`/pen up/down live
under "Manual control".

## Ported protocol knowledge

* Character-counting stream flow control vs the GRBL 128-byte RX
  buffer (keep the buffer full so the planner keeps lookahead).
* Realtime bytes: `!` hold, `~` resume, `?` status, 0x18 soft reset --
  and soft reset only after motion reports stopped.
* Abort recovery captures `WCO:` from status reports so the carriage
  can return Home via `G53` when homing is disabled.
* Z convention: Z0 = pen raised, larger Z = pen on paper.
* Coordinates: SVG user units are machine mm 1:1, in the SVG's own
  system (viewBox origin = machine 0,0). The machine homes ($H) to the
  top-left, +X is right, and down the page is NEGATIVE machine Y, so
  the G-code emits `Y = -svg_y`. The preview draws the SVG as-is.

## Tests

    cargo test
