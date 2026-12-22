//! GRBL 1.1 machine control: a single-threaded connection actor that
//! owns the serial port, streams jobs with character-counting flow
//! control, and handles status / pause / abort / recovery.
//!
//! Domain boundary: everything that talks to the printer lives here.
//! Both front-ends (CLI, GUI) only exchange `Command`s and `Event`s
//! over channels, so they can never contend for the port.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver, Sender};
use serialport::SerialPort;

use config::MachineCaps;

pub const BAUD: u32 = 115_200;
/// GRBL 1.1 serial receive buffer size; streaming keeps
/// `pending bytes + line length <= RX_BUFFER - 1`.
pub const RX_BUFFER: usize = 128;

const RT_FEED_HOLD: &[u8] = b"!";
const RT_CYCLE_START: &[u8] = b"~";
const RT_SOFT_RESET: &[u8] = b"\x18";
const RT_STATUS: &[u8] = b"?";

const PORT_READ_TIMEOUT: Duration = Duration::from_millis(10);
const OK_TIMEOUT: Duration = Duration::from_secs(30);
const HOME_TIMEOUT: Duration = Duration::from_secs(120);
const BANNER_WAIT: Duration = Duration::from_secs(2);
const STATUS_POLL_INTERVAL: Duration = Duration::from_millis(150);

// ---------------------------------------------------------------- types

/// One color layer of a plot job: its G-code plus the pen color it
/// needs.
#[derive(Debug, Clone)]
pub struct LayerJob {
    pub color: String,
    pub gcode: Vec<String>,
}

/// A full multi-layer plot.
#[derive(Debug, Clone)]
pub struct PlotJob {
    pub layers: Vec<LayerJob>,
    pub header: Vec<String>,
    pub footer: Vec<String>,
    /// Machine mm where the pen parks before each layer (the streamer
    /// moves here and waits for the pen change). Set from the job
    /// settings' start position.
    pub park_xy: (f64, f64),
    pub pen_up_z: f64,
    pub z_feed: f64,
}

impl PlotJob {
    /// Lines the streamer will send: header, park + per layer, footer
    /// + sync. Used for progress reporting.
    pub fn total_lines(&self) -> usize {
        self.header.len()
            + self.footer.len()
            + 1
            + self.layers.iter().map(|l| l.gcode.len() + 1).sum::<usize>()
    }
}

/// A parsed GRBL status report `<State|MPos:...|WCO:...|...>`.
#[derive(Debug, Clone)]
pub struct StatusReport {
    pub state: String,
    pub wco: Option<(f64, f64)>,
    pub mpos: Option<(f64, f64, f64)>,
}

pub fn parse_status(line: &str) -> Option<StatusReport> {
    let rest = line.strip_prefix('<')?.strip_suffix('>')?;
    let mut parts = rest.split('|');
    let state = parts.next()?.to_string();
    let mut report = StatusReport {
        state,
        wco: None,
        mpos: None,
    };
    for field in parts {
        if let Some(v) = field.strip_prefix("WCO:") {
            let nums: Vec<f64> = v.split(',').filter_map(|n| n.parse().ok()).collect();
            if nums.len() >= 2 {
                report.wco = Some((nums[0], nums[1]));
            }
        } else if let Some(v) = field.strip_prefix("MPos:") {
            let nums: Vec<f64> = v.split(',').filter_map(|n| n.parse().ok()).collect();
            if nums.len() >= 3 {
                report.mpos = Some((nums[0], nums[1], nums[2]));
            }
        }
    }
    Some(report)
}

/// Commands to the machine actor.
#[derive(Debug)]
pub enum Command {
    /// Open a serial port by name. Emits `Connected`/`ConnectionFailed`.
    Connect(String),
    Disconnect,
    SendJob(PlotJob),
    Pause,
    Resume,
    /// Controlled stop: decelerate, soft-reset, pen up, return Home.
    Stop,
    /// Acknowledge a pen change and continue the job.
    ConfirmPenChange,
    /// Short interactive commands (Home, Unlock, Set origin, Pen up/down...).
    SendLines(Vec<String>),
    /// Read `$$` and emit `Settings`.
    QuerySettings,
}

/// Events from the machine actor.
#[derive(Debug)]
pub enum Event {
    Connected {
        port: String,
        banner: String,
    },
    ConnectionFailed(String),
    Disconnected,
    Settings(MachineCaps),
    Status(StatusReport),
    JobStarted {
        total_lines: usize,
    },
    LayerStarted {
        index: usize,
        color: String,
    },
    PenChange {
        index: usize,
        color: String,
    },
    Progress {
        done: usize,
        total: usize,
    },
    Paused,
    Resumed,
    /// Terminal job event: `ok` = plotted to the end.
    JobEnded {
        ok: bool,
        message: String,
    },
    /// An interactive `SendLines` batch finished.
    CommandDone,
    /// Free-form text for consoles.
    Log(String),
}

/// Handle to the machine actor: clone-able command sender plus the
/// event receiver.
#[derive(Debug)]
pub struct MachineHandle {
    cmd: Sender<Command>,
    pub events: Receiver<Event>,
}

impl MachineHandle {
    pub fn spawn() -> Self {
        let (cmd_tx, cmd_rx) = unbounded();
        let (event_tx, event_rx) = unbounded();
        thread::Builder::new()
            .name("grbl-actor".into())
            .spawn(move || Actor::new(cmd_rx, event_tx).run())
            .expect("spawn grbl actor");
        Self {
            cmd: cmd_tx,
            events: event_rx,
        }
    }

    pub fn send(&self, cmd: Command) {
        // Unbounded channel; only fails if the actor thread is gone.
        let _ = self.cmd.send(cmd);
    }

    /// Wait for a terminal job event, printing/ignoring the rest.
    pub fn wait_for_job_end(&self) -> Event {
        for ev in self.events.iter() {
            if let Event::JobEnded { .. } = ev {
                return ev;
            }
        }
        unreachable!("channel closed without JobEnded")
    }
}

pub fn list_serial_ports() -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(ports) = serialport::available_ports() {
        for p in ports {
            let desc = match &p.port_type {
                serialport::SerialPortType::UsbPort(u) => u
                    .product
                    .clone()
                    .or_else(|| u.manufacturer.clone())
                    .unwrap_or_else(|| "USB serial".into()),
                serialport::SerialPortType::PciPort => "PCI".into(),
                serialport::SerialPortType::BluetoothPort => "Bluetooth".into(),
                _ => "serial".into(),
            };
            out.push((p.port_name, desc));
        }
    }
    out
}

// ---------------------------------------------------------------- actor

/// Where the streamer is inside the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Header,
    /// Stream the park move for layer `i`.
    Park(usize),
    /// Poll `?` until Idle after the park move.
    WaitIdlePark(usize),
    /// Job is parked; waiting for the user to fit the next pen.
    WaitPen(usize),
    Layer(usize),
    Footer,
    /// Poll `?` until Idle after the footer.
    Drain,
}

/// The park move for a job: rapid to the configured start position.
fn park_line(job: &PlotJob) -> String {
    format!("G0 X{} Y{}", fmt_num(job.park_xy.0), fmt_num(job.park_xy.1))
}

/// Same number formatting as the svg2gcode emitters: three decimals,
/// trailing zeros stripped.
fn fmt_num(v: f64) -> String {
    let mut s = format!("{v:.3}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

struct StreamState {
    phase: Phase,
    job: PlotJob,
    /// Byte length of each line sent but not yet acked.
    pending: VecDeque<usize>,
    /// Lines of the current block not yet sent.
    remaining: VecDeque<String>,
    done: usize,
    total: usize,
    paused: bool,
    saw_idle: bool,
    last_status_poll: Option<Instant>,
}

impl StreamState {
    fn new(job: PlotJob) -> Self {
        let total = job.total_lines();
        let remaining = job.header.clone().into();
        Self {
            phase: Phase::Header,
            job,
            pending: VecDeque::new(),
            remaining,
            done: 0,
            total,
            paused: false,
            saw_idle: false,
            last_status_poll: None,
        }
    }

    fn pending_bytes(&self) -> usize {
        self.pending.iter().sum()
    }
}

struct Actor {
    cmd_rx: Receiver<Command>,
    event_tx: Sender<Event>,
    port: Option<Box<dyn SerialPort>>,
    rxbuf: Vec<u8>,
    stream: Option<StreamState>,
    aborting: bool,
    abort_message: Option<String>,
}

impl Actor {
    fn new(cmd_rx: Receiver<Command>, event_tx: Sender<Event>) -> Self {
        Self {
            cmd_rx,
            event_tx,
            port: None,
            rxbuf: Vec::new(),
            stream: None,
            aborting: false,
            abort_message: None,
        }
    }

    fn emit(&self, ev: Event) {
        let _ = self.event_tx.send(ev);
    }

    fn log(&self, msg: impl Into<String>) {
        self.emit(Event::Log(msg.into()));
    }

    // ---- low-level serial helpers ----

    fn write_bytes(&mut self, bytes: &[u8]) -> bool {
        match self.port.as_mut() {
            Some(port) => port.write_all(bytes).is_ok(),
            None => false,
        }
    }

    fn send_line(&mut self, line: &str) {
        let mut data = line.trim().as_bytes().to_vec();
        data.push(b'\n');
        self.write_bytes(&data);
    }

    fn send_realtime(&mut self, code: &[u8]) {
        self.write_bytes(code);
    }

    /// Move whatever bytes arrived into `rxbuf`; return all complete
    /// lines (trimmed). Blocks at most one port-read timeout.
    fn read_lines(&mut self) -> Vec<String> {
        let mut chunk = [0u8; 1024];
        if let Some(port) = self.port.as_mut() {
            match port.read(&mut chunk) {
                Ok(0) | Err(_) => {}
                Ok(n) => self.rxbuf.extend_from_slice(&chunk[..n]),
            }
        }
        let mut lines = Vec::new();
        while let Some(pos) = self.rxbuf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.rxbuf.drain(..=pos).collect();
            line.pop(); // \n
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if !line.is_empty() {
                if let Ok(text) = String::from_utf8(line) {
                    lines.push(text);
                }
            }
        }
        lines
    }

    fn clear_input(&mut self) {
        self.rxbuf.clear();
        if let Some(port) = self.port.as_mut() {
            let _ = port.clear(serialport::ClearBuffer::Input);
        }
    }

    /// Send one line, block until `ok`/`error`/timeout, while keeping
    /// Stop responsive. Returns "ok" or the response/error text.
    fn line_wait_ok(&mut self, line: &str, timeout: Duration) -> String {
        self.send_line(line);
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.drain_commands();
            if self.aborting {
                return "aborted".into();
            }
            for resp in self.read_lines() {
                if resp == "ok" || resp.starts_with("error") || resp.starts_with("ALARM") {
                    return resp;
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        format!("timeout: no response to {line}")
    }

    // ---- command handling ----

    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            self.handle_command(cmd);
        }
    }

    fn handle_command(&mut self, cmd: Command) {
        match cmd {
            Command::Connect(name) => self.connect(&name),
            Command::Disconnect => self.disconnect(),
            Command::SendJob(job) => self.start_job(job),
            Command::Pause => {
                if self.stream.is_some() {
                    self.send_realtime(RT_FEED_HOLD);
                    if let Some(s) = self.stream.as_mut() {
                        s.paused = true;
                    }
                    self.emit(Event::Paused);
                    self.log(">> paused (feed hold)");
                }
            }
            Command::Resume => {
                if let Some(s) = self.stream.as_mut() {
                    s.paused = false;
                }
                self.send_realtime(RT_CYCLE_START);
                self.emit(Event::Resumed);
                self.log(">> resumed");
            }
            Command::Stop => {
                self.aborting = true;
                // Feed hold first: decelerate before any reset.
                self.send_realtime(RT_FEED_HOLD);
            }
            Command::ConfirmPenChange => {
                if let Some(s) = self.stream.as_mut() {
                    if let Phase::WaitPen(i) = s.phase {
                        s.phase = Phase::Layer(i);
                        s.remaining = s.job.layers[i].gcode.clone().into();
                        s.pending.clear();
                        let color = s.job.layers[i].color.clone();
                        self.emit(Event::LayerStarted { index: i, color });
                    }
                }
            }
            Command::SendLines(lines) => {
                if self.port.is_none() {
                    self.log("Not connected.");
                    self.emit(Event::CommandDone);
                } else if self.stream.is_some() {
                    self.log("Busy -- wait for the current operation.");
                    self.emit(Event::CommandDone);
                } else {
                    self.run_interactive(lines);
                    self.emit(Event::CommandDone);
                }
            }
            Command::QuerySettings => {
                if self.port.is_some() && self.stream.is_none() {
                    self.query_settings();
                }
            }
        }
    }

    // ---- connect / disconnect ----

    fn connect(&mut self, name: &str) {
        if self.port.is_some() {
            self.disconnect();
        }
        match serialport::new(name, BAUD)
            .timeout(PORT_READ_TIMEOUT)
            .open()
        {
            Ok(mut port) => {
                // Wake GRBL: it sleeps until it sees a newline.
                let _ = port.write(b"\r\n\r\n");
                thread::sleep(BANNER_WAIT);
                let _ = port.clear(serialport::ClearBuffer::Input);
                let mut chunk = [0u8; 4096];
                let mut banner = String::new();
                if let Ok(n) = port.read(&mut chunk) {
                    banner.push_str(&String::from_utf8_lossy(&chunk[..n]));
                }
                self.port = Some(port);
                self.rxbuf.clear();
                self.aborting = false;
                let banner = if banner.trim().is_empty() {
                    "(no banner received -- check the port)".to_string()
                } else {
                    banner.trim().to_string()
                };
                self.emit(Event::Connected {
                    port: name.to_string(),
                    banner,
                });
            }
            Err(e) => {
                self.emit(Event::ConnectionFailed(format!("{name}: {e}")));
            }
        }
    }

    fn disconnect(&mut self) {
        if self.stream.is_some() {
            self.aborting = true;
            self.recover_after_stop();
        }
        self.port = None;
        self.rxbuf.clear();
        self.emit(Event::Disconnected);
    }

    // ---- main loop ----

    fn run(&mut self) {
        loop {
            self.drain_commands();
            if self.stream.is_some() && self.aborting {
                self.recover_after_stop();
                continue;
            }
            let busy = self.pump();
            if !busy {
                // Pacing: wait for a command (channel close = quit).
                let timeout = if self.port.is_some() {
                    Duration::from_millis(10)
                } else {
                    Duration::from_millis(50)
                };
                match self.cmd_rx.recv_timeout(timeout) {
                    Ok(cmd) => self.handle_command(cmd),
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                    Err(_) => {}
                }
            }
        }
        self.port = None;
    }

    /// One servicing pass. Returns true while a job is active.
    fn pump(&mut self) -> bool {
        let lines = self.read_lines();
        if self.stream.is_none() {
            self.pump_idle(lines);
            return false;
        }
        let mut s = self.stream.take().expect("stream present");
        if self.aborting {
            self.stream = Some(s);
            return true;
        }
        for line in lines {
            if let Some(status) = parse_status(&line) {
                self.emit(Event::Status(status));
            } else {
                self.handle_stream_line(&mut s, line);
            }
            if self.aborting {
                break;
            }
        }
        if !self.aborting {
            self.fill_rx_buffer(&mut s);
            self.service_waits(&mut s);
        }
        // service_waits may have finished the job (stream set to None).
        if self.stream.is_none() {
            return false;
        }
        self.stream = Some(s);
        true
    }

    fn pump_idle(&mut self, lines: Vec<String>) {
        for line in lines {
            if let Some(status) = parse_status(&line) {
                self.emit(Event::Status(status));
            } else if line == "ok" {
                // stray ack; nothing to do
            } else {
                self.log(format!("  {line}"));
            }
        }
    }

    // ---- streaming (character-counting protocol) ----

    fn start_job(&mut self, job: PlotJob) {
        if self.port.is_none() {
            self.log("Not connected.");
            return;
        }
        if self.stream.is_some() {
            self.log("Busy -- a plot is already running.");
            return;
        }
        self.aborting = false;
        self.abort_message = None;
        let total = job.total_lines();
        self.log(format!(
            "Starting plot: {} layer(s), {} lines.",
            job.layers.len(),
            total
        ));
        self.emit(Event::JobStarted { total_lines: total });
        self.stream = Some(StreamState::new(job));
    }

    /// Keep GRBL's receive buffer full rather than waiting for an
    /// `ok` per line -- this is what lets the motion planner hold
    /// lookahead through short segments.
    fn fill_rx_buffer(&mut self, s: &mut StreamState) {
        if s.paused
            || !matches!(
                s.phase,
                Phase::Header | Phase::Park(_) | Phase::Layer(_) | Phase::Footer
            )
        {
            return;
        }
        while let Some(line) = s.remaining.front().cloned() {
            let mut data = line.trim().as_bytes().to_vec();
            data.push(b'\n');
            if s.pending_bytes() + data.len() > RX_BUFFER - 1 {
                break;
            }
            s.remaining.pop_front();
            if self.write_bytes(&data) {
                s.pending.push_back(data.len());
            } else {
                self.abort_with("serial write failed".into());
                return;
            }
        }
    }

    fn handle_stream_line(&mut self, s: &mut StreamState, line: String) {
        if line == "ok" {
            if s.pending.pop_front().is_some() {
                s.done += 1;
                self.emit(Event::Progress {
                    done: s.done,
                    total: s.total,
                });
            }
            if s.pending.is_empty() && s.remaining.is_empty() {
                self.advance_phase(s);
            }
        } else if line.starts_with("error") || line.starts_with("ALARM") {
            self.abort_with(format!("GRBL said '{line}' while streaming"));
        }
        // anything else (status reports, banners) is ignored
    }

    fn advance_phase(&mut self, s: &mut StreamState) {
        match s.phase {
            Phase::Header => {
                s.phase = Phase::Park(0);
                s.remaining = vec![park_line(&s.job)].into();
            }
            Phase::Park(i) => {
                s.phase = Phase::WaitIdlePark(i);
                s.last_status_poll = None;
            }
            Phase::Layer(i) => {
                if i + 1 < s.job.layers.len() {
                    s.phase = Phase::Park(i + 1);
                    s.remaining = vec![park_line(&s.job)].into();
                } else {
                    s.phase = Phase::Footer;
                    let mut lines = s.job.footer.clone();
                    lines.push("G4 P0".into()); // sync/flush
                    s.remaining = lines.into();
                }
            }
            Phase::Footer => {
                s.phase = Phase::Drain;
                s.last_status_poll = None;
            }
            _ => {}
        }
    }

    /// Phases that poll `?` and wait for the machine to be Idle.
    fn service_waits(&mut self, s: &mut StreamState) {
        let now = Instant::now();
        let poll_due = s
            .last_status_poll
            .map(|t| now.duration_since(t) >= STATUS_POLL_INTERVAL)
            .unwrap_or(true);
        match s.phase {
            Phase::WaitIdlePark(i) if s.saw_idle => {
                s.saw_idle = false;
                s.phase = Phase::WaitPen(i);
                let color = s.job.layers[i].color.clone();
                self.emit(Event::PenChange {
                    index: i,
                    color: color.clone(),
                });
                self.log(format!(
                    ">> waiting for pen {color} (layer {}/{})",
                    i + 1,
                    s.job.layers.len()
                ));
            }
            Phase::Drain if s.saw_idle => {
                self.finish_job(true, "plot complete".into());
            }
            Phase::WaitIdlePark(_) | Phase::Drain if poll_due => {
                s.last_status_poll = Some(now);
                self.send_realtime(RT_STATUS);
            }
            _ => {}
        }
    }

    fn abort_with(&mut self, message: String) {
        self.aborting = true;
        self.abort_message = Some(message);
    }

    fn finish_job(&mut self, ok: bool, message: String) {
        self.stream = None;
        self.abort_message = None;
        self.emit(Event::JobEnded { ok, message });
    }

    // ---- abort / recovery ----

    /// Controlled stop: the feed hold sent with Stop is decelerating
    /// the machine. Wait for a real stop, soft-reset, unlock, pen up,
    /// return Home (via $H or the recorded machine coordinates), and
    /// restore the work origin. Soft reset only AFTER motion stopped:
    /// resetting mid-motion slams the steppers and loses position.
    fn recover_after_stop(&mut self) {
        let job = self.stream.take();
        let message = self
            .abort_message
            .take()
            .unwrap_or_else(|| "Plot aborted by user.".into());
        self.aborting = false;
        if job.is_none() {
            return;
        }
        if self.port.is_none() {
            self.finish_job(false, message);
            return;
        }

        self.log(">> stopping (decelerating)...");
        let mut wco: Option<(f64, f64)> = None;
        let mut stopped = false;
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            self.send_realtime(RT_STATUS);
            let mut got: Option<StatusReport> = None;
            let until = Instant::now() + Duration::from_millis(400);
            while Instant::now() < until {
                for line in self.read_lines() {
                    if let Some(status) = parse_status(&line) {
                        got = Some(status);
                    }
                }
                if got.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            if let Some(status) = got {
                self.emit(Event::Status(status.clone()));
                wco = wco.or(status.wco);
                if status.state.starts_with("Hold:0")
                    || status.state == "Idle"
                    || status.state.starts_with("Alarm")
                {
                    stopped = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
        if !stopped {
            self.log(">> machine did not report a stop; resetting anyway");
        }

        self.send_realtime(RT_SOFT_RESET);
        thread::sleep(Duration::from_millis(1200));
        self.clear_input();

        let (pen_up_z, z_feed) = job
            .as_ref()
            .map(|s| (s.job.pen_up_z, s.job.z_feed))
            .unwrap_or((0.0, 2500.0));
        self.line_wait_ok("$X", OK_TIMEOUT);
        self.line_wait_ok("G90", OK_TIMEOUT);
        self.line_wait_ok(
            &format!("G1 Z{} F{}", trim(pen_up_z), trim(z_feed)),
            OK_TIMEOUT,
        );

        self.log(">> returning to Home...");
        let resp = self.line_wait_ok("$H", HOME_TIMEOUT);
        if resp == "ok" {
            self.line_wait_ok("G92 X0 Y0", OK_TIMEOUT);
            self.log(">> homed; parked at Home, origin restored");
        } else if let Some((wx, wy)) = wco {
            self.log(format!(
                ">> homing unavailable ({resp}); returning via machine coordinates"
            ));
            self.line_wait_ok(&format!("G53 G0 X{} Y{}", trim(wx), trim(wy)), OK_TIMEOUT);
            self.wait_for_idle(Duration::from_secs(30));
            self.line_wait_ok("G92 X0 Y0", OK_TIMEOUT);
            self.log(">> parked at Home, origin restored");
        } else {
            self.log(
                ">> could not return to Home: no origin offset captured. \
                 Move the carriage and set the origin before the next plot.",
            );
        }
        self.finish_job(false, message);
    }

    /// Poll `?` until the machine reports Idle (or Hold/Alarm).
    fn wait_for_idle(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.send_realtime(RT_STATUS);
            let until = Instant::now() + Duration::from_millis(400);
            let mut got: Option<StatusReport> = None;
            while Instant::now() < until {
                for line in self.read_lines() {
                    if let Some(status) = parse_status(&line) {
                        got = Some(status);
                    }
                }
                if got.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            if let Some(status) = got {
                self.emit(Event::Status(status.clone()));
                if status.state == "Idle" || status.state.starts_with("Alarm") {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    // ---- interactive commands ----

    fn run_interactive(&mut self, lines: Vec<String>) {
        for line in lines {
            if self.aborting || self.port.is_none() {
                break;
            }
            self.log(format!("> {line}"));
            let is_home = line.trim() == "$H";
            let resp = self.line_wait_ok(&line, if is_home { HOME_TIMEOUT } else { OK_TIMEOUT });
            if is_home && resp == "ok" {
                self.line_wait_ok("G92 X0 Y0", OK_TIMEOUT);
                self.log(">> homed; origin set at Home");
            } else if resp == "ok" {
                self.log("  ok");
            } else {
                self.log(format!("  {resp}"));
                break;
            }
        }
        if self.aborting {
            // A Stop arrived during the command: clear the flag and
            // report. The machine sits in feed hold, which is safe;
            // reconnect or send commands to continue.
            self.aborting = false;
            self.abort_message = None;
            self.log(
                ">> stopped (feed hold active). The machine is held; \
                      send more commands or Disconnect to end.",
            );
        }
    }

    fn query_settings(&mut self) {
        self.log("> $$");
        self.send_line("$$");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut settings: Vec<String> = Vec::new();
        while Instant::now() < deadline {
            self.drain_commands();
            if self.aborting {
                return;
            }
            for line in self.read_lines() {
                if line == "ok" || line.starts_with("error") {
                    let caps = MachineCaps::from_setting_lines(settings.iter().map(|s| s.as_str()));
                    self.log(format!(
                        "Firmware limits: max rate X={} Y={} mm/min, accel X={} Y={} mm/s^2, homing {}",
                        trim(caps.max_feed_x),
                        trim(caps.max_feed_y),
                        trim(caps.accel_x),
                        trim(caps.accel_y),
                        if caps.homing_enabled { "on" } else { "off" }
                    ));
                    self.emit(Event::Settings(caps));
                    return;
                }
                settings.push(line);
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.log("timeout reading $$");
    }
}

fn trim(v: f64) -> String {
    let mut s = format!("{v:.3}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status_reports() {
        let s = parse_status("<Idle|MPos:12.5,0.000,3.0|FS:0,0|WCO:10.000,20.000,0.000>")
            .expect("status");
        assert_eq!(s.state, "Idle");
        assert_eq!(s.mpos, Some((12.5, 0.0, 3.0)));
        assert_eq!(s.wco, Some((10.0, 20.0)));

        assert!(parse_status("<Run|MPos:1,2,3>").is_some());
        assert!(parse_status("ok").is_none());
        assert!(parse_status("<Hold:0|MPos:1,2,3>").is_some());
    }

    #[test]
    fn char_counting_never_exceeds_rx_buffer() {
        let mut s = StreamState::new(PlotJob {
            layers: vec![LayerJob {
                color: "#000000".into(),
                gcode: vec![],
            }],
            // A block far bigger than the 128-byte RX buffer.
            header: (0..200).map(|i| format!("G1 X{i} Y{i}")).collect(),
            footer: vec!["G0 X0 Y0".into()],
            park_xy: (0.0, 0.0),
            pen_up_z: 0.0,
            z_feed: 2500.0,
        });
        // Fill what fits in the buffer, ack nothing: must stop at 127.
        let mut sent = 0usize;
        while let Some(line) = s.remaining.front().cloned() {
            let len = line.len() + 1;
            if s.pending_bytes() + len > RX_BUFFER - 1 {
                break;
            }
            s.remaining.pop_front();
            s.pending.push_back(len);
            sent += 1;
        }
        assert!(sent > 0);
        assert!(s.pending_bytes() <= RX_BUFFER - 1);
        assert!(!s.remaining.is_empty());
    }

    #[test]
    fn total_lines_counts_parks_and_sync() {
        let job = PlotJob {
            layers: vec![
                LayerJob {
                    color: "a".into(),
                    gcode: vec!["G1 X1".into(); 10],
                },
                LayerJob {
                    color: "b".into(),
                    gcode: vec!["G1 X2".into(); 5],
                },
            ],
            header: vec!["G21".into(), "G90".into()],
            footer: vec!["G0 X0 Y0".into()],
            park_xy: (0.0, 0.0),
            pen_up_z: 0.0,
            z_feed: 2500.0,
        };
        // 2 header + (10+1 park) + (5+1 park) + 1 sync + 1 footer = 21
        assert_eq!(job.total_lines(), 21);
    }
}
