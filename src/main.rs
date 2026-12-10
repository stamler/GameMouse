//! GameMouse: use a game controller as a mouse and arrow keys on macOS.
//!
//! One executable, two roles. Started normally it is the settings app: a
//! window showing the config UI. Started with `--agent` (by launchd) it is the
//! background task: it reads the controller, posts mouse/keyboard events and
//! serves the config API on localhost. When the controller is idle the task
//! blocks, so it uses no CPU.

mod config;
mod launchd;
mod output;
mod server;
mod window;

use config::*;
use gilrs::{Axis, Button, EventType, GilrsBuilder};
use output::Output;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PORT: u16 = 47800;

/// What the config page shows live.
#[derive(Default, Clone)]
pub struct Live {
    pub name: String,
    pub connected: bool,
    pub trusted: bool,
    pub paused: bool,
    /// Left X, left Y, right X, right Y; up and right are positive.
    pub axes: [f32; 4],
    /// Buttons currently down, as bits in `config::BUTTONS` order.
    pub buttons: u32,
    pub held: [bool; 2],
    pub latch: [bool; 2],
}

pub struct Shared {
    pub cfg: Mutex<Config>,
    pub live: Mutex<Live>,
}

pub static QUIT: AtomicBool = AtomicBool::new(false);
/// Paused from the controller (hold Select + Start). Not saved: a restart resumes.
pub static PAUSED: AtomicBool = AtomicBool::new(false);
/// How long Select + Start must be held to pause or resume.
const PAUSE_HOLD: Duration = Duration::from_secs(1);
const PAUSE_COMBO: u32 = 1 << 12 | 1 << 13;

extern "C" fn on_signal(_: libc::c_int) {
    QUIT.store(true, Ordering::SeqCst);
}

/// Key codes of the modifier keys, in `config::MODS` order.
const MOD_KEYS: [u16; 5] = [55, 56, 58, 59, 63];
/// How long Cmd/Ctrl/Opt stay down after a sticky press.
const STICKY: Duration = Duration::from_millis(700);

struct Engine {
    /// Controller buttons currently down, as bits.
    pressed: u32,
    /// What each pressed button was bound to when it went down, so its release
    /// undoes the right thing even if settings changed meanwhile.
    active: [Binding; BUTTONS.len()],
    /// Mouse button locks toggled on: left, right, middle.
    latch: [bool; 3],
    /// Next auto-repeat time for each held key binding.
    repeat: [Option<Instant>; BUTTONS.len()],
    /// How many held bindings are holding each modifier down.
    mods: [u8; 5],
    /// Modifiers kept down by sticky presses, and when to let go of them.
    sticky: u8,
    sticky_until: Instant,
    /// Hold-to-talk releases waiting to send their closing key press: when,
    /// key code, modifiers. Pressing the button again in time cancels it, so
    /// the same dictation session carries on.
    closing: [Option<(Instant, u16, u8)>; BUTTONS.len()],
    /// Pressed buttons that are doing their layer assignment, as bits.
    layered: u32,
    /// While a layered button is down, the layer button's own held modifiers
    /// (say Shift) are lifted so they don't leak into the layered action:
    /// the layer button's index and the modifiers to put back.
    suspended: Option<(usize, u8)>,
    /// Velocity contributed by each stick, px/s.
    vel: [(f64, f64); 2],
}

impl Engine {
    fn new() -> Self {
        Engine {
            pressed: 0,
            active: [Binding::None; BUTTONS.len()],
            latch: [false; 3],
            repeat: [None; BUTTONS.len()],
            mods: [0; 5],
            sticky: 0,
            sticky_until: Instant::now(),
            closing: [None; BUTTONS.len()],
            layered: 0,
            suspended: None,
            vel: [(0.0, 0.0); 2],
        }
    }

    /// Modifiers we are currently holding down, as `config::MODS` bits.
    fn held_mods(&self) -> u8 {
        (0..5).filter(|&m| self.mods[m] > 0).fold(0, |bits, m| bits | 1 << m)
    }

    fn mods_down(&mut self, mask: u8, out: &mut Output) {
        for m in (0..5).filter(|m| mask & 1 << m != 0) {
            self.mods[m] += 1;
            if self.mods[m] == 1 {
                out.key(MOD_KEYS[m], true, false, self.held_mods());
            }
        }
    }

    fn mods_up(&mut self, mask: u8, out: &mut Output) {
        for m in (0..5).rev().filter(|m| mask & 1 << m != 0) {
            if self.mods[m] > 0 {
                self.mods[m] -= 1;
                if self.mods[m] == 0 {
                    out.key(MOD_KEYS[m], false, false, self.held_mods());
                }
            }
        }
    }

    /// One full key press with the given modifiers around it.
    fn tap(&mut self, code: u16, mods: u8, out: &mut Output) {
        self.mods_down(mods, out);
        if code != NO_KEY {
            out.key(code, true, false, self.held_mods());
            out.key(code, false, false, self.held_mods());
        }
        self.mods_up(mods, out);
    }

    fn release_all(&mut self, out: &mut Output) {
        for i in 0..BUTTONS.len() {
            if let (Some(_), Binding::Key { code, .. }) = (self.repeat[i].take(), self.active[i]) {
                out.key(code, false, false, self.held_mods());
            }
            self.active[i] = Binding::None;
            // Don't leave dictation listening.
            if let Some((_, code, mods)) = self.closing[i].take() {
                self.tap(code, mods, out);
            }
        }
        for m in (0..5).rev() {
            if std::mem::take(&mut self.mods[m]) > 0 {
                out.key(MOD_KEYS[m], false, false, self.held_mods());
            }
        }
        self.pressed = 0;
        self.sticky = 0;
        self.latch = [false; 3];
        self.layered = 0;
        self.suspended = None;
        self.vel = [(0.0, 0.0); 2];
        self.sync_mouse(out);
    }

    /// Makes each mouse button match what the pressed buttons and locks ask for.
    fn sync_mouse(&self, out: &mut Output) {
        for m in 0..3 {
            let held = (0..BUTTONS.len())
                .any(|i| self.pressed >> i & 1 != 0 && self.active[i] == Binding::Mouse(m));
            out.set_button(m, held || self.latch[m]);
        }
    }

    fn button(&mut self, bit: u32, pressed: bool, cfg: &Config, out: &mut Output) {
        let i = bit as usize;
        let now = Instant::now();
        if pressed {
            let held_layer = cfg.layer.filter(|&l| l != i && self.pressed >> l & 1 != 0);
            let binding = match held_layer {
                Some(l) if cfg.layer_binds[i] != Binding::None => {
                    self.layered |= 1 << bit;
                    if let (None, Binding::Key { mods, mode: Mode::Hold, .. }) = (self.suspended, self.active[l]) {
                        self.mods_up(mods, out);
                        self.suspended = Some((l, mods));
                    }
                    cfg.layer_binds[i]
                }
                _ => cfg.binds[i],
            };
            self.active[i] = binding;
            self.pressed |= 1 << bit;
            match binding {
                Binding::Lock(m) => self.latch[m] = !self.latch[m],
                Binding::Key { code, mods, mode } => match mode {
                    Mode::Hold => {
                        self.mods_down(mods, out);
                        if code != NO_KEY {
                            out.key(code, true, false, self.held_mods());
                            let delay = Duration::from_secs_f64(cfg[REPEAT_DELAY] / 1000.0);
                            self.repeat[i] = Some(now + delay);
                        }
                    }
                    Mode::Tap => self.tap(code, mods, out),
                    Mode::TapBoth => {
                        // Pressed again before the closing press went out:
                        // keep the session going instead of restarting it.
                        if self.closing[i].take().is_none() {
                            self.tap(code, mods, out);
                        }
                    }
                    Mode::Sticky => {
                        // Shift only applies to this press (it reverses the app
                        // switcher); the other modifiers stay down for a while.
                        let fresh = mods & !SHIFT & !self.sticky;
                        self.mods_down(fresh, out);
                        self.sticky |= fresh;
                        self.sticky_until = now + STICKY;
                        self.tap(code, mods & SHIFT, out);
                    }
                },
                Binding::App(name) => launch("/usr/bin/open", &["-a", name.as_str()]),
                Binding::Shortcut(name) => launch("/usr/bin/shortcuts", &["run", name.as_str()]),
                Binding::Mouse(_) | Binding::None => {}
            }
        } else {
            let binding = std::mem::replace(&mut self.active[i], Binding::None);
            self.pressed &= !(1 << bit);
            match binding {
                // A normal click also releases the lock.
                Binding::Mouse(m) => self.latch[m] = false,
                Binding::Key { code, mods, mode: Mode::Hold } => {
                    if self.repeat[i].take().is_some() {
                        out.key(code, false, false, self.held_mods());
                    }
                    // If these modifiers are lifted for a layered action they are
                    // already up; just forget them.
                    if self.suspended.is_some_and(|(l, _)| l == i) {
                        self.suspended = None;
                    } else {
                        self.mods_up(mods, out);
                    }
                }
                Binding::Key { code, mods, mode: Mode::TapBoth } => {
                    // Keep listening a little longer so the last words aren't cut off.
                    let tail = Duration::from_secs_f64(cfg[TALK_TAIL] / 1000.0);
                    self.closing[i] = Some((now + tail, code, mods));
                }
                _ => {}
            }
            // Last layered button released: give the layer button its modifiers back.
            self.layered &= !(1 << bit);
            if self.layered == 0 {
                if let Some((l, mods)) = self.suspended.take() {
                    if self.pressed >> l & 1 != 0 {
                        self.mods_down(mods, out);
                    }
                }
            }
        }
        self.sync_mouse(out);
    }

    /// Advances pointer motion, scrolling and key repeat by `dt` seconds.
    /// Returns true while there is still something to animate.
    fn tick(&mut self, axes: &[f32; 4], dt: f64, cfg: &Config, out: &mut Output) -> bool {
        let mut active = false;
        let (mut dx, mut dy) = (0.0, 0.0);
        let (mut sx, mut sy) = (0.0, 0.0);
        for s in 0..2 {
            let c = &cfg.values[STICK + s * STICK_LEN..][..STICK_LEN];
            let (x, y) = (axes[s * 2] as f64, -(axes[s * 2 + 1] as f64));
            let mag = x.hypot(y);
            let dz = c[DEADZONE];
            let target = if mag > dz && mag > 0.0 {
                let m = ((mag - dz) / (1.0 - dz)).min(1.0);
                let speed = c[MAX_SPEED] * m.powf(c[CURVE]);
                (x / mag * speed, y / mag * speed)
            } else {
                (0.0, 0.0)
            };
            let tau = c[SMOOTHING] / 1000.0;
            let k = if tau > 0.0 { 1.0 - (-dt / tau).exp() } else { 1.0 };
            let v = &mut self.vel[s];
            v.0 += (target.0 - v.0) * k;
            v.1 += (target.1 - v.1) * k;
            if target == (0.0, 0.0) && v.0.hypot(v.1) < 2.0 {
                *v = (0.0, 0.0);
            }
            if s == 1 && cfg[RIGHT_SCROLLS] != 0.0 {
                sx += v.0 * dt;
                sy += v.1 * dt;
            } else {
                dx += v.0 * dt;
                dy += v.1 * dt;
            }
            active |= *v != (0.0, 0.0) || target != (0.0, 0.0);
        }
        if dx != 0.0 || dy != 0.0 {
            out.move_by(dx, dy);
        }
        if sx != 0.0 || sy != 0.0 {
            // Natural: the content follows the stick, like two fingers on a trackpad.
            let dir = if cfg[SCROLL_NATURAL] != 0.0 { 1.0 } else { -1.0 };
            out.scroll_by(sx * dir, sy * dir);
        }

        let now = Instant::now();
        let interval = Duration::from_secs_f64(cfg[REPEAT_INTERVAL] / 1000.0);
        for i in 0..BUTTONS.len() {
            if let (Some(t), Binding::Key { code, .. }) = (self.repeat[i], self.active[i]) {
                active = true;
                if now >= t {
                    out.key(code, true, true, self.held_mods());
                    self.repeat[i] = Some(now + interval);
                }
            }
        }
        for i in 0..BUTTONS.len() {
            if let Some((t, code, mods)) = self.closing[i] {
                active = true;
                if now >= t {
                    self.closing[i] = None;
                    self.tap(code, mods, out);
                }
            }
        }
        if self.sticky != 0 {
            active = true;
            if now >= self.sticky_until {
                let mask = std::mem::take(&mut self.sticky);
                self.mods_up(mask, out);
            }
        }
        active
    }
}

/// Starts a program without waiting for it; a helper thread collects its exit.
fn launch(program: &str, args: &[&str]) {
    if let Ok(mut child) = std::process::Command::new(program).args(args).spawn() {
        std::thread::spawn(move || drop(child.wait()));
    }
}

fn button_bit(b: Button) -> Option<u32> {
    Some(match b {
        Button::South => 0,
        Button::East => 1,
        Button::West => 2,
        Button::North => 3,
        Button::DPadUp => 4,
        Button::DPadDown => 5,
        Button::DPadLeft => 6,
        Button::DPadRight => 7,
        Button::LeftTrigger => 8,
        Button::RightTrigger => 9,
        Button::LeftTrigger2 => 10,
        Button::RightTrigger2 => 11,
        Button::Select => 12,
        Button::Start => 13,
        Button::Mode => 14,
        Button::LeftThumb => 15,
        Button::RightThumb => 16,
        _ => return None,
    })
}

fn axis_index(a: Axis) -> Option<usize> {
    Some(match a {
        Axis::LeftStickX => 0,
        Axis::LeftStickY => 1,
        Axis::RightStickX => 2,
        Axis::RightStickY => 3,
        _ => return None,
    })
}

/// A running process can keep seeing a stale "not trusted" answer after the
/// user grants Accessibility permission. A fresh process sees the truth, so
/// ask one, and when it says yes, restart in place.
fn restart_if_newly_trusted() {
    use std::os::unix::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return };
    let granted = std::process::Command::new(&exe)
        .arg("--check-trust")
        .status()
        .is_ok_and(|s| s.success());
    if granted {
        println!("Accessibility permission granted; restarting.");
        let _ = std::process::Command::new(exe).exec();
    }
}

fn main() {
    let has = |flag: &str| std::env::args().any(|a| a == flag);
    if has("--check-trust") {
        std::process::exit(!output::accessibility_trusted(false) as i32);
    }
    if has("--agent") { agent() } else { window::run() }
}

/// The background task: serves the config API and runs the controller engine.
fn agent() -> ! {
    // Already running (the port is ours): nothing to do. Exit cleanly so
    // launchd does not treat it as a crash and retry.
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", PORT)) else {
        eprintln!("Port {PORT} is in use; GameMouse is probably already running.");
        std::process::exit(0);
    };

    let shared = Arc::new(Shared { cfg: Mutex::new(config::load()), live: Mutex::new(Live::default()) });
    {
        let shared = shared.clone();
        std::thread::spawn(move || server::serve(shared, listener));
    }

    unsafe {
        libc::signal(libc::SIGINT, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
    }

    let trusted = output::accessibility_trusted(true);
    println!("GameMouse background task is running.");
    if !trusted {
        println!(
            "Waiting for Accessibility permission (System Settings > Privacy & Security > Accessibility)."
        );
    }
    engine(shared, trusted)
}

/// Reads the controller and drives the pointer until asked to quit.
fn engine(shared: Arc<Shared>, mut trusted: bool) -> ! {
    // Raw events: we do our own deadzone and d-pad hat conversion.
    let mut gilrs = match GilrsBuilder::new().with_default_filters(false).build() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("Could not start controller input: {e}");
            std::process::exit(1);
        }
    };

    let mut out = Output::new();
    let mut eng = Engine::new();
    let mut live = Live { trusted, ..Live::default() };
    let mut last_tick = Instant::now();
    let mut last_trust_check = Instant::now();
    let mut active = false;
    let mut was_enabled = true;
    let mut refresh_pads = true;
    let mut combo_since: Option<Instant> = None;
    let mut combo_fired = false;

    while !QUIT.load(Ordering::SeqCst) {
        let cfg = *shared.cfg.lock().unwrap();
        // Holding Select + Start pauses or resumes, as a way to stop without the app.
        if live.buttons & PAUSE_COMBO != PAUSE_COMBO {
            combo_since = None;
        } else if combo_since.get_or_insert(Instant::now()).elapsed() >= PAUSE_HOLD && !combo_fired {
            combo_fired = true;
            PAUSED.fetch_xor(true, Ordering::SeqCst);
        }
        combo_fired &= combo_since.is_some();
        let paused = PAUSED.load(Ordering::SeqCst);
        let enabled = cfg[ENABLED] != 0.0 && trusted && !paused;
        if was_enabled && !enabled {
            eng.release_all(&mut out);
        }
        was_enabled = enabled;

        // While something is moving, poll; otherwise sleep until the controller speaks.
        let mut ev = if active {
            gilrs.next_event()
        } else {
            gilrs.next_event_blocking(Some(Duration::from_millis(250)))
        };
        while let Some(e) = ev {
            // Button changes from this event, as (bit, pressed). A d-pad that
            // reports as a hat axis becomes two direction buttons here.
            let mut changes = [None; 2];
            match e.event {
                EventType::ButtonPressed(b, _) | EventType::ButtonReleased(b, _) => {
                    let pressed = matches!(e.event, EventType::ButtonPressed(..));
                    changes[0] = button_bit(b).map(|bit| (bit, pressed));
                }
                EventType::AxisChanged(Axis::DPadY, v, _) => {
                    changes = [Some((4, v > 0.5)), Some((5, v < -0.5))];
                }
                EventType::AxisChanged(Axis::DPadX, v, _) => {
                    changes = [Some((6, v < -0.5)), Some((7, v > 0.5))];
                }
                EventType::AxisChanged(a, v, _) => {
                    if let Some(i) = axis_index(a) {
                        live.axes[i] = v;
                    }
                }
                EventType::Connected => refresh_pads = true,
                EventType::Disconnected => {
                    refresh_pads = true;
                    live.axes = [0.0; 4];
                    live.buttons = 0;
                    eng.release_all(&mut out);
                }
                _ => {}
            }
            for (bit, pressed) in changes.into_iter().flatten() {
                if (live.buttons >> bit & 1 != 0) != pressed {
                    live.buttons ^= 1 << bit;
                    if enabled {
                        eng.button(bit, pressed, &cfg, &mut out);
                    }
                }
            }
            ev = gilrs.next_event();
        }

        if refresh_pads {
            refresh_pads = false;
            let names: Vec<String> = gilrs.gamepads().map(|(_, g)| g.name().to_string()).collect();
            live.connected = !names.is_empty();
            live.name = names.join(", ");
            println!("Controller: {}", if live.connected { &live.name } else { "none" });
        }

        let now = Instant::now();
        // After an idle wait, don't treat the whole wait as one giant step.
        let dt = if active { (now - last_tick).as_secs_f64().min(0.05) } else { 0.0 };
        last_tick = now;
        active = enabled && eng.tick(&live.axes, dt, &cfg, &mut out);

        if now - last_trust_check > Duration::from_secs(2) {
            last_trust_check = now;
            let t = output::accessibility_trusted(false);
            if !t {
                restart_if_newly_trusted();
            }
            if t && !trusted {
                println!("Accessibility permission granted.");
            }
            trusted = t;
        }
        live.trusted = trusted;
        live.paused = paused;
        live.held = [out.down[0], out.down[1]];
        live.latch = [eng.latch[0], eng.latch[1]];
        *shared.live.lock().unwrap() = live.clone();

        if active {
            let period = Duration::from_secs_f64(1.0 / cfg[TICK_HZ]);
            std::thread::sleep(period.saturating_sub(now.elapsed()));
        }
    }

    // Never leave a mouse button or arrow key stuck down.
    eng.release_all(&mut out);
    std::process::exit(0);
}
