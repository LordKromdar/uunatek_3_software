//! Application state and non-UI behavior for plotter-gui: machine
//! connection events, SVG documents, job building and G-code export.
//! Rendering lives in the `panels/` modules, laid out by `shell`.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;

use config::{JobSettings, MachineCaps};
use crossbeam_channel::{unbounded, Receiver};
use eframe::egui;
use grbl::{Command, Event, LayerJob, MachineHandle, PlotJob};
use svg2gcode::{self, Artwork};

use crate::shell::{self, Step};
use crate::util::{load_last_dir, state_file, LoadResult};

/// One open SVG file in the session (issue #3).
pub(crate) struct Document {
    pub(crate) path: PathBuf,
    pub(crate) artwork: Option<Artwork>,
    /// Layer selection, parallel to `artwork.layers`.
    pub(crate) layer_enabled: Vec<bool>,
    /// Pen binding per layer, parallel to `artwork.layers`; an index into
    /// `PlotterApp::pens`, or None for "auto" (match by color / layer order).
    pub(crate) layer_pen: Vec<Option<usize>>,
    pub(crate) loader: Option<Receiver<LoadResult>>,
    /// Whether the document's layer tree is expanded in the Pens & layers panel.
    pub(crate) expanded: bool,
}

/// A physical pen in the pen library (issue #2).
#[derive(Clone)]
pub(crate) struct Pen {
    pub(crate) name: String,
    pub(crate) color: String, // hex
}

/// Info for the pen-change pause dialog.
pub(crate) struct PenChange {
    pub(crate) job_index: usize,
    pub(crate) color: String,
    pub(crate) pen_name: Option<String>,
}

/// Normalize a hex color for comparison.
fn norm_hex(s: &str) -> String {
    s.trim_start_matches('#').to_lowercase()
}

impl Document {
    pub(crate) fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

pub(crate) struct PlotterApp {
    pub(crate) machine: MachineHandle,
    pub(crate) ports: Vec<(String, String)>,
    pub(crate) port_sel: usize,
    pub(crate) connected: bool,
    pub(crate) plotting: bool,
    pub(crate) paused: bool,
    pub(crate) caps: Option<MachineCaps>,

    /// Open SVG documents; `active` indexes the one shown in the preview.
    pub(crate) documents: Vec<Document>,
    pub(crate) active: usize,

    /// The pen library (issue #2).
    pub(crate) pens: Vec<Pen>,

    pub(crate) settings: JobSettings,
    /// Last directory used in a file dialog, persisted across runs.
    pub(crate) last_dir: Option<PathBuf>,

    pub(crate) console: VecDeque<String>,
    pub(crate) progress: (usize, usize),
    pub(crate) status: Option<String>,
    pub(crate) pen_change: Option<PenChange>,
    pub(crate) save_gcode_to: Option<PathBuf>,

    /// Layer indices (of the active document) in the currently running job.
    pub(crate) job_layers: Vec<usize>,
    /// (doc, layer) entry currently being plotted.
    pub(crate) doing: Option<(usize, usize)>,
    /// (doc, layer) entries finished in the current/last plot run.
    pub(crate) done: HashSet<(usize, usize)>,

    /// Currently selected workflow step in the navigation shell.
    pub(crate) step: Step,
    /// Whether the steps sidebar is collapsed to the icon-only rail.
    pub(crate) steps_collapsed: bool,
}

impl PlotterApp {
    pub(crate) fn new() -> Self {
        Self {
            machine: MachineHandle::spawn(),
            ports: grbl::list_serial_ports(),
            port_sel: 0,
            connected: false,
            plotting: false,
            paused: false,
            caps: None,
            documents: Vec::new(),
            active: 0,
            pens: Vec::new(),
            settings: JobSettings::load_or_default(),
            last_dir: load_last_dir(),
            console: VecDeque::new(),
            progress: (0, 1),
            status: None,
            pen_change: None,
            save_gcode_to: None,
            job_layers: Vec::new(),
            doing: None,
            done: HashSet::new(),
            step: Step::Documents,
            steps_collapsed: false,
        }
    }

    /// A file dialog that starts in the last-used directory (if known).
    pub(crate) fn file_dialog(&self) -> rfd::FileDialog {
        let dlg = rfd::FileDialog::new();
        match &self.last_dir {
            Some(dir) => dlg.set_directory(dir),
            None => dlg,
        }
    }

    /// Remember the directory of a chosen path, persisted across runs.
    pub(crate) fn remember_dir(&mut self, path: &std::path::Path) {
        if let Some(dir) = path.parent().filter(|d| d.is_dir()) {
            self.last_dir = Some(dir.to_path_buf());
            if let Some(state) = state_file() {
                if let Some(parent) = state.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&state, dir.to_string_lossy().as_bytes());
            }
        }
    }

    pub(crate) fn log(&mut self, text: impl Into<String>) {
        let text = text.into();
        println!("{text}");
        self.console.push_back(text);
        while self.console.len() > 1000 {
            self.console.pop_front();
        }
    }

    pub(crate) fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Connected { port, banner } => {
                self.connected = true;
                self.log(format!("Connected to {port}"));
                self.log(banner);
                self.machine.send(Command::QuerySettings);
            }
            Event::ConnectionFailed(e) => {
                self.connected = false;
                self.log(format!("Connection failed: {e}"));
            }
            Event::Disconnected => {
                self.connected = false;
                self.plotting = false;
                self.log("Disconnected.");
            }
            Event::Settings(caps) => {
                self.log(format!(
                    "Firmware limits: max rate X={} Y={} mm/min, accel X={} Y={} mm/s^2, homing {}",
                    svg2gcode::fmt_num(caps.max_feed_x),
                    svg2gcode::fmt_num(caps.max_feed_y),
                    svg2gcode::fmt_num(caps.accel_x),
                    svg2gcode::fmt_num(caps.accel_y),
                    if caps.homing_enabled { "on" } else { "off" },
                ));
                let cap = caps.feed_cap();
                if cap > 0.0 && cap < self.settings.draw_feed {
                    self.log(format!(
                        "NOTE: firmware caps feed at {} mm/min; your draw feed will be limited.",
                        svg2gcode::fmt_num(cap)
                    ));
                }
                self.caps = Some(caps);
                // Home if the firmware supports it; otherwise set the
                // origin at the current carriage position.
                if caps.homing_enabled {
                    self.log("Homing ($H)... the carriage will move.");
                    self.machine
                        .send(Command::SendLines(vec!["$X".into(), "$H".into()]));
                } else {
                    self.log("Homing is disabled ($22=0); using the current position as origin.");
                    self.machine.send(Command::SendLines(vec![
                        "$X".into(),
                        "G92 X0 Y0".into(),
                        "G90".into(),
                    ]));
                }
            }
            Event::Status(st) => self.status = Some(st.state),
            Event::JobStarted { total_lines } => {
                self.plotting = true;
                self.paused = false;
                self.progress = (0, total_lines);
                self.done.clear();
                self.doing = None;
            }
            Event::LayerStarted { index, color } => {
                self.log(format!(">> plotting layer {}: {}", index + 1, color));
                // Track queue state for the Run panel's flat list.
                if let Some(&li) = self.job_layers.get(index) {
                    let d = self.active;
                    self.doing = Some((d, li));
                    for (pos, &l) in self.job_layers.iter().enumerate() {
                        if pos < index {
                            self.done.insert((d, l));
                        }
                    }
                }
            }
            Event::PenChange { index, color } => {
                let pen_name = self
                    .job_layers
                    .get(index)
                    .and_then(|&li| self.pen_of_layer(self.active, li))
                    .map(|p| p.name.clone());
                self.pen_change = Some(PenChange {
                    job_index: index,
                    color,
                    pen_name,
                });
            }
            Event::Progress { done, total } => self.progress = (done, total),
            Event::Paused => self.paused = true,
            Event::Resumed => self.paused = false,
            Event::JobEnded { ok, message } => {
                self.plotting = false;
                self.paused = false;
                self.pen_change = None;
                self.doing = None;
                if ok {
                    let d = self.active;
                    for &l in &self.job_layers {
                        self.done.insert((d, l));
                    }
                }
                self.log(format!(
                    ">> job ended ({}): {}",
                    if ok { "ok" } else { "stopped" },
                    message
                ));
            }
            Event::CommandDone => {}
            Event::Log(text) => self.log(text),
        }
    }

    // ---- SVG documents ----

    pub(crate) fn active_document(&self) -> Option<&Document> {
        self.documents.get(self.active)
    }

    pub(crate) fn has_artwork(&self) -> bool {
        self.active_document().is_some_and(|d| d.artwork.is_some())
    }

    fn spawn_loader(&mut self, path: &std::path::Path) -> Receiver<LoadResult> {
        let flatness = self.settings.flatness_mm;
        let (tx, rx) = unbounded();
        self.log(format!(
            "Loading {} (quality {} mm)...",
            path.display(),
            svg2gcode::fmt_num(flatness)
        ));
        let thread_path = path.to_path_buf();
        std::thread::spawn(move || {
            let result = match svg2gcode::load_svg(&thread_path, flatness) {
                Ok(art) => LoadResult::Loaded(art),
                Err(e) => LoadResult::Failed(format!("{e:#}")),
            };
            let _ = tx.send(result);
        });
        rx
    }

    /// Open an SVG as a new document in the session and make it active.
    pub(crate) fn open_svg(&mut self, path: PathBuf) {
        let rx = self.spawn_loader(&path);
        self.documents.push(Document {
            path,
            artwork: None,
            layer_enabled: Vec::new(),
            layer_pen: Vec::new(),
            loader: Some(rx),
            expanded: true,
        });
        self.active = self.documents.len() - 1;
    }

    /// Re-parse a document's SVG from disk (e.g. after editing the source
    /// file in external software). Keeps the old artwork until the new
    /// one loads successfully.
    pub(crate) fn reload_document(&mut self, index: usize) {
        let Some(path) = self.documents.get(index).map(|d| d.path.clone()) else {
            return;
        };
        let rx = self.spawn_loader(&path);
        if let Some(doc) = self.documents.get_mut(index) {
            doc.loader = Some(rx);
        }
    }

    /// Close a document, keeping the active document stable when possible.
    pub(crate) fn close_document(&mut self, index: usize) {
        if index >= self.documents.len() {
            return;
        }
        let doc = self.documents.remove(index);
        self.log(format!("Closed {}", doc.path.display()));
        if self.active > index {
            self.active -= 1;
        }
        if self.active >= self.documents.len() {
            self.active = self.documents.len().saturating_sub(1);
        }
    }

    pub(crate) fn poll_loader(&mut self) {
        let pens = self.pens.clone();
        let mut logs = Vec::new();
        for doc in &mut self.documents {
            let Some(rx) = &doc.loader else { continue };
            let Ok(result) = rx.try_recv() else { continue };
            doc.loader = None;
            match result {
                LoadResult::Loaded(art) => {
                    let n_colors = art.layers.len();
                    let n_paths = art.total_polylines();
                    doc.layer_enabled = art.layers.iter().map(|_| true).collect();
                    // Default pen binding: match the layer color to a pen color.
                    doc.layer_pen = art
                        .layers
                        .iter()
                        .map(|l| {
                            pens.iter()
                                .position(|p| norm_hex(&p.color) == norm_hex(&l.color))
                        })
                        .collect();
                    doc.artwork = Some(art);
                    logs.push(format!(
                        "Loaded {} ({} color(s), {} path(s)).",
                        doc.name(),
                        n_colors,
                        n_paths
                    ));
                }
                LoadResult::Failed(e) => {
                    logs.push(format!("Could not load {}: {e}", doc.path.display()));
                }
            }
        }
        for msg in logs {
            self.log(msg);
        }
    }

    /// Enabled layer indices of the active document, in plot order:
    /// layers bound to a pen come first, ordered by pen (then layer);
    /// unbound layers follow in layer order.
    pub(crate) fn selected_layers(&self) -> Vec<usize> {
        let Some(doc) = self.active_document() else {
            return Vec::new();
        };
        let mut v: Vec<usize> = doc
            .layer_enabled
            .iter()
            .enumerate()
            .filter(|(_, enabled)| **enabled)
            .map(|(i, _)| i)
            .collect();
        v.sort_by_key(|&i| {
            (
                doc.layer_pen
                    .get(i)
                    .copied()
                    .flatten()
                    .unwrap_or(usize::MAX),
                i,
            )
        });
        v
    }

    /// The pen bound to a layer of a document, if any.
    pub(crate) fn pen_of_layer(&self, doc_i: usize, layer_i: usize) -> Option<&Pen> {
        let doc = self.documents.get(doc_i)?;
        let pen_i = doc.layer_pen.get(layer_i).copied().flatten()?;
        self.pens.get(pen_i)
    }

    /// Remove a pen from the library and fix up all layer bindings.
    pub(crate) fn remove_pen(&mut self, pen_i: usize) {
        if pen_i >= self.pens.len() {
            return;
        }
        self.pens.remove(pen_i);
        for doc in &mut self.documents {
            for lp in &mut doc.layer_pen {
                match *lp {
                    Some(p) if p == pen_i => *lp = None,
                    Some(p) if p > pen_i => *lp = Some(p - 1),
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn build_job(&self) -> Option<PlotJob> {
        let doc = self.active_document()?;
        let art = doc.artwork.as_ref()?;
        let s = &self.settings;
        let mut layers = Vec::new();
        for idx in self.selected_layers() {
            let layer = &art.layers[idx];
            layers.push(LayerJob {
                color: layer.color.clone(),
                gcode: svg2gcode::generate_layer_gcode(layer, s),
            });
        }
        Some(PlotJob {
            layers,
            header: svg2gcode::header_gcode(s),
            footer: svg2gcode::footer_gcode(s),
            park_xy: s.park_position(),
            pen_up_z: s.pen_up_z,
            z_feed: s.z_feed,
        })
    }

    pub(crate) fn save_gcode(&self, path: &std::path::Path) -> anyhow::Result<usize> {
        let doc = self
            .active_document()
            .ok_or_else(|| anyhow::anyhow!("no document"))?;
        let art = doc
            .artwork
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("no artwork"))?;
        let s = &self.settings;
        let mut lines = vec!["; plotter-gui export".to_string()];
        lines.extend(svg2gcode::export_header_gcode(s));
        for (i, &idx) in self.selected_layers().iter().enumerate() {
            let layer = &art.layers[idx];
            lines.push(format!("; ---- layer {}: {} ----", i + 1, layer.color));
            if i > 0 {
                lines.push(svg2gcode::park_move_gcode(s));
                lines.push("M0 ; pen change -- press cycle start to resume".into());
            }
            lines.extend(svg2gcode::generate_layer_gcode(layer, s));
        }
        lines.extend(svg2gcode::footer_gcode(s));
        std::fs::write(path, lines.join("\n") + "\n")?;
        Ok(lines.len())
    }
}

impl Default for PlotterApp {
    fn default() -> Self {
        Self::new()
    }
}

impl eframe::App for PlotterApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(ev) = self.machine.events.try_recv() {
            self.on_event(ev);
        }
        self.poll_loader();

        shell::ui(self, ctx);
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}
