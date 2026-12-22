//! plotter-cli -- command-line front-end.
//!
//! Subcommands map to the four domains: SVG->G-code (`gcode`), machine
//! interaction (`settings`, `send`, `home`), streaming (`plot`), and
//! port discovery (`ports`). Everything talks to the plotter through
//! the `grbl` connection actor.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use config::JobSettings;
use crossbeam_channel::unbounded;
use grbl::{Command, Event, LayerJob, MachineHandle, PlotJob};
use svg2gcode::{self, Artwork};

#[derive(Parser)]
#[command(name = "plotter-cli", about = "Pen plotter controller (GRBL / iDraw)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List available serial ports.
    Ports,
    /// Connect, read firmware settings (`$$`), print machine caps.
    Settings {
        /// Serial port, e.g. /dev/ttyUSB0 or COM3.
        #[arg(short, long)]
        port: String,
    },
    /// Send one or more short G-code commands, e.g. `G92 X0 Y0`.
    Send {
        #[arg(short, long)]
        port: String,
        /// Commands to send, in order.
        lines: Vec<String>,
    },
    /// Home the machine and set the origin at Home ($H, G92).
    Home {
        #[arg(short, long)]
        port: String,
    },
    /// Stream a multi-color SVG as a plot; prompts for pen changes.
    Plot {
        #[arg(short, long)]
        port: String,
        /// SVG file (text must be converted to paths).
        #[arg(short, long)]
        svg: PathBuf,
        /// Job settings TOML (see settings-example.toml).
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// Skip these colors, e.g. --skip #ffffff --skip #00ff00.
        #[arg(long = "skip")]
        skip: Vec<String>,
    },
    /// Export G-code to a file instead of streaming (M0 pen-change
    /// pauses between colors).
    Gcode {
        #[arg(short, long)]
        svg: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        #[arg(short, long)]
        config: Option<PathBuf>,
        #[arg(long = "skip")]
        skip: Vec<String>,
    },
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().cmd {
        Cmd::Ports => {
            for (dev, desc) in grbl::list_serial_ports() {
                println!("{dev:<24} {desc}");
            }
            Ok(())
        }
        Cmd::Settings { port } => run_settings(&port),
        Cmd::Send { port, lines } => run_send(&port, lines),
        Cmd::Home { port } => run_home(&port),
        Cmd::Plot {
            port,
            svg,
            config,
            skip,
        } => run_plot(&port, &svg, config, skip),
        Cmd::Gcode {
            svg,
            out,
            config,
            skip,
        } => run_gcode(&svg, &out, config, skip),
    }
}

// ---------------------------------------------------------------- job

fn load_settings(config: &Option<PathBuf>) -> anyhow::Result<JobSettings> {
    match config {
        Some(path) => JobSettings::load(path),
        None => Ok(JobSettings::default()),
    }
}

fn selected_layers<'a>(
    art: &'a Artwork,
    skip: &[String],
) -> Vec<(usize, &'a svg2gcode::ColorLayer)> {
    art.layers
        .iter()
        .enumerate()
        .filter(|(_, l)| !skip.contains(&l.color))
        .collect()
}

fn build_plot_job(art: &Artwork, s: &JobSettings, skip: &[String]) -> PlotJob {
    let layers = selected_layers(art, skip)
        .into_iter()
        .map(|(_, layer)| LayerJob {
            color: layer.color.clone(),
            gcode: svg2gcode::generate_layer_gcode(layer, s),
        })
        .collect();
    PlotJob {
        layers,
        header: svg2gcode::header_gcode(s),
        footer: svg2gcode::footer_gcode(s),
        park_xy: s.park_position(),
        pen_up_z: s.pen_up_z,
        z_feed: s.z_feed,
    }
}

// ---------------------------------------------------------------- machine helpers

fn wait_for_event(handle: &MachineHandle, mut pred: impl FnMut(&Event) -> bool) {
    for ev in handle.events.iter() {
        print_event(&ev, false);
        if pred(&ev) {
            return;
        }
    }
}

fn print_event(ev: &Event, interactive: bool) {
    match ev {
        Event::Log(text) => {
            if interactive {
                println!("\r{text}");
            } else {
                println!("{text}");
            }
        }
        Event::Connected { port, banner } => println!("Connected to {port}: {banner}"),
        Event::ConnectionFailed(e) => println!("Connection failed: {e}"),
        Event::Disconnected => println!("Disconnected."),
        Event::Settings(caps) => {
            println!(
                "Firmware limits: max rate X={} Y={} mm/min, accel X={} Y={} mm/s^2, \
                 homing {} ($22), junction deviation {}",
                trim(caps.max_feed_x),
                trim(caps.max_feed_y),
                trim(caps.accel_x),
                trim(caps.accel_y),
                if caps.homing_enabled { "on" } else { "off" },
                trim(caps.junction_deviation)
            );
            let cap = caps.feed_cap();
            if cap > 0.0 && cap < 10_000.0 {
                println!("NOTE: firmware caps feed at {} mm/min.", trim(cap));
            }
        }
        Event::Status(st) => {
            if interactive {
                println!("\r[status: {}]", st.state);
            }
        }
        Event::JobStarted { total_lines } => {
            println!("Streaming {total_lines} lines.")
        }
        Event::LayerStarted { index, color } => {
            println!(">> plotting layer {}: {}", index + 1, color)
        }
        Event::PenChange { index, color } => {
            println!("\n>> LAYER {}: fit the pen for color {}", index + 1, color)
        }
        Event::Progress { done, total } => {
            print!("\r  progress: {done}/{total} lines");
            let _ = std::io::stdout().flush();
        }
        Event::Paused => println!("\n>> paused (feed hold)"),
        Event::Resumed => println!(">> resumed"),
        Event::JobEnded { ok, message } => {
            println!(
                "\n>> job ended ({}): {}",
                if *ok { "ok" } else { "stopped" },
                message
            )
        }
        Event::CommandDone => {}
    }
}

fn trim(v: f64) -> String {
    svg2gcode::fmt_num(v)
}

fn run_settings(port: &str) -> anyhow::Result<()> {
    let handle = MachineHandle::spawn();
    handle.send(Command::Connect(port.to_string()));
    for ev in handle.events.iter() {
        print_event(&ev, false);
        match ev {
            Event::Connected { .. } => handle.send(Command::QuerySettings),
            Event::Settings(_) | Event::ConnectionFailed(_) => break,
            _ => {}
        }
    }
    handle.send(Command::Disconnect);
    Ok(())
}

fn run_send(port: &str, lines: Vec<String>) -> anyhow::Result<()> {
    if lines.is_empty() {
        anyhow::bail!("no commands given");
    }
    let handle = MachineHandle::spawn();
    handle.send(Command::Connect(port.to_string()));
    wait_for_event(&handle, |ev| {
        matches!(ev, Event::ConnectionFailed(_) | Event::Connected { .. })
    });
    handle.send(Command::SendLines(lines));
    wait_for_event(&handle, |ev| matches!(ev, Event::CommandDone));
    handle.send(Command::Disconnect);
    Ok(())
}

fn run_home(port: &str) -> anyhow::Result<()> {
    run_send(port, vec!["$H".into()])
}

// ---------------------------------------------------------------- plot

fn run_plot(
    port: &str,
    svg: &Path,
    config: Option<PathBuf>,
    skip: Vec<String>,
) -> anyhow::Result<()> {
    let art = svg2gcode::load_svg(svg, JobSettings::default().flatness_mm)?;
    let s = load_settings(&config)?;
    let job = build_plot_job(&art, &s, &skip);

    println!(
        "Loaded {}: {} layer(s), {} polyline(s).",
        svg.display(),
        job.layers.len(),
        art.total_polylines()
    );
    let est: f64 = selected_layers(&art, &skip)
        .into_iter()
        .map(|(_, l)| svg2gcode::estimate_time_minutes(l, &s))
        .sum();
    let total_lines = job.total_lines();
    println!(
        "Job: {total_lines} G-code lines, ~{:.0} min of drawing (estimate).",
        est
    );
    if job.layers.is_empty() {
        anyhow::bail!("no layers selected (all skipped?)");
    }

    let handle = MachineHandle::spawn();

    // Connect, read settings, home or set origin -- mirroring the
    // Python connect setup.
    handle.send(Command::Connect(port.to_string()));
    wait_for_event(&handle, |ev| {
        matches!(ev, Event::ConnectionFailed(_) | Event::Connected { .. })
    });
    handle.send(Command::QuerySettings);
    let mut caps_homing = false;
    let mut connected = false;
    for ev in handle.events.iter() {
        print_event(&ev, false);
        match ev {
            Event::Connected { .. } => connected = true,
            Event::Settings(caps) => {
                caps_homing = caps.homing_enabled;
                break;
            }
            Event::ConnectionFailed(_) => break,
            _ => {}
        }
    }
    anyhow::ensure!(connected, "could not connect to {port}");

    if !caps_homing {
        println!("Homing is disabled ($22=0); using the current carriage position as origin.");
        handle.send(Command::SendLines(vec![
            "$X".into(),
            "G92 X0 Y0".into(),
            "G90".into(),
        ]));
    } else {
        println!("Homing ($H)... the carriage will move.");
        handle.send(Command::SendLines(vec!["$X".into(), "$H".into()]));
    }
    wait_for_event(&handle, |ev| matches!(ev, Event::CommandDone));
    println!("Origin (X0 Y0) set.");

    // Stream the job; stdin drives pause/resume/stop and pen changes.
    println!("Controls: [p]ause  [r]esume  [s]top; press <Enter> at a pen prompt.");
    handle.send(Command::SendJob(job));

    let (stdin_tx, stdin_rx) = unbounded::<String>();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines().map_while(Result::ok) {
            if stdin_tx.send(line.trim().to_string()).is_err() {
                break;
            }
        }
    });

    loop {
        crossbeam_channel::select! {
            recv(handle.events) -> ev => {
                let ev = ev?;
                print_event(&ev, true);
                match ev {
                    Event::PenChange { color, .. } => {
                        print!("\n  Pen {color} fitted? Press <Enter> to draw, or type a command first: ");
                        let _ = std::io::stdout().flush();
                    }
                    Event::JobEnded { .. } => break,
                    _ => {}
                }
            }
            recv(stdin_rx) -> line => {
                let line = line?;
                match line.as_str() {
                    "p" | "pause" => handle.send(Command::Pause),
                    "r" | "resume" => handle.send(Command::Resume),
                    "s" | "stop" => handle.send(Command::Stop),
                    "q" | "quit" => handle.send(Command::Stop),
                    "" => handle.send(Command::ConfirmPenChange),
                    other => println!("\n  unknown command {other:?} (p=pause r=resume s=stop, Enter=confirm pen)"),
                }
            }
        }
    }
    handle.send(Command::Disconnect);
    Ok(())
}

// ---------------------------------------------------------------- gcode export

fn run_gcode(
    svg: &Path,
    out: &PathBuf,
    config: Option<PathBuf>,
    skip: Vec<String>,
) -> anyhow::Result<()> {
    let art = svg2gcode::load_svg(svg, JobSettings::default().flatness_mm)?;
    let s = load_settings(&config)?;
    let layers = selected_layers(&art, &skip);
    if layers.is_empty() {
        anyhow::bail!("no layers selected");
    }

    let mut lines = vec!["; plotter-cli export".to_string()];
    lines.extend(svg2gcode::export_header_gcode(&s));
    for (i, (_, layer)) in layers.iter().enumerate() {
        lines.push(format!("; ---- layer {}: {} ----", i + 1, layer.color));
        if i > 0 {
            lines.push(svg2gcode::park_move_gcode(&s));
            lines.push("M0 ; pen change -- press cycle start to resume".into());
        }
        lines.extend(svg2gcode::generate_layer_gcode(layer, &s));
    }
    lines.extend(svg2gcode::footer_gcode(&s));

    std::fs::write(out, lines.join("\n") + "\n")?;
    println!("Saved {} lines to {}", lines.len(), out.display());
    Ok(())
}
