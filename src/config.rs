//! Settings: numbers plus one binding per controller button, stored as a flat
//! TOML file and exchanged with the config UI as a flat JSON object. No value
//! contains a comma or quote, so no parser crates are needed.

use std::path::PathBuf;

pub struct Field {
    pub key: &'static str,
    pub def: f64,
    pub min: f64,
    pub max: f64,
    pub boolean: bool,
}

const fn num(key: &'static str, def: f64, min: f64, max: f64) -> Field {
    Field { key, def, min, max, boolean: false }
}
const fn flag(key: &'static str, def: bool) -> Field {
    Field { key, def: def as u8 as f64, min: 0.0, max: 1.0, boolean: true }
}

pub const ENABLED: usize = 0;
/// Left stick block starts here; the right stick block follows with the same layout.
pub const STICK: usize = 2;
pub const STICK_LEN: usize = 4;
pub const MAX_SPEED: usize = 0;
pub const DEADZONE: usize = 1;
pub const CURVE: usize = 2;
pub const SMOOTHING: usize = 3;
pub const REPEAT_DELAY: usize = 10;
pub const REPEAT_INTERVAL: usize = 11;
pub const TICK_HZ: usize = 12;
pub const RIGHT_SCROLLS: usize = 13;
pub const SCROLL_NATURAL: usize = 14;
pub const TALK_TAIL: usize = 15;

pub const FIELDS: [Field; 16] = [
    flag("enabled", true),
    flag("swap_face_buttons", false),
    num("left_max_speed", 1500.0, 50.0, 8000.0),
    num("left_deadzone", 0.12, 0.0, 0.9),
    num("left_curve", 2.0, 0.5, 5.0),
    num("left_smoothing_ms", 60.0, 0.0, 500.0),
    num("right_max_speed", 1500.0, 50.0, 8000.0),
    num("right_deadzone", 0.12, 0.0, 0.9),
    num("right_curve", 2.0, 0.5, 5.0),
    num("right_smoothing_ms", 60.0, 0.0, 500.0),
    num("key_repeat_delay_ms", 350.0, 100.0, 2000.0),
    num("key_repeat_interval_ms", 40.0, 10.0, 500.0),
    num("tick_hz", 120.0, 30.0, 500.0),
    flag("right_stick_scrolls", true),
    flag("scroll_natural", true),
    num("talk_release_delay_ms", 800.0, 0.0, 5000.0),
];

/// Controller buttons that can be assigned, in the bit order used everywhere.
/// Face buttons are named by position, not by the letter printed on them.
pub const BUTTONS: [&str; 17] = [
    "south", "east", "west", "north", "dpad_up", "dpad_down", "dpad_left", "dpad_right", "l1", "r1",
    "l2", "r2", "select", "start", "home", "l3", "r3",
];

/// How a key binding responds to the button.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    /// Key is down while the button is down, and auto-repeats.
    Hold,
    /// One key press when the button goes down.
    Tap,
    /// One key press when the button goes down and another when it comes up.
    /// Turns a toggle shortcut such as dictation into hold-to-talk.
    TapBoth,
    /// One key press, but Cmd/Ctrl/Opt stay down briefly afterwards so
    /// repeated presses step through the app switcher.
    Sticky,
}
const MODES: [(&str, Mode); 4] =
    [("hold", Mode::Hold), ("tap", Mode::Tap), ("tap_both", Mode::TapBoth), ("sticky", Mode::Sticky)];

/// Key binding with no key: just the modifiers.
pub const NO_KEY: u16 = 0xFFFF;
/// Modifier names and their bits in `Binding::Key::mods`, in key-event order.
pub const MODS: [(&str, u8); 5] = [("cmd", 1), ("shift", 2), ("opt", 4), ("ctrl", 8), ("fn", 16)];
pub const SHIFT: u8 = 2;
const MOUSE: [&str; 3] = ["left", "right", "middle"];

/// What a controller button does. Stored as text such as `mouse:left`,
/// `lock:right` or `key:cmd+shift+48:sticky` (48 is a macOS virtual key code).
#[derive(Clone, Copy, PartialEq)]
pub enum Binding {
    None,
    /// Mouse button held while the controller button is held.
    Mouse(usize),
    /// Each press locks or unlocks a mouse button.
    Lock(usize),
    Key { code: u16, mods: u8, mode: Mode },
}

impl Binding {
    fn parse(s: &str) -> Option<Binding> {
        let mut parts = s.split(':');
        let mouse = |name: Option<&str>| MOUSE.iter().position(|m| Some(*m) == name);
        match parts.next()? {
            "none" => Some(Binding::None),
            "mouse" => mouse(parts.next()).map(Binding::Mouse),
            "lock" => mouse(parts.next()).map(Binding::Lock),
            "key" => {
                let (mut code, mut mods) = (NO_KEY, 0);
                for part in parts.next()?.split('+') {
                    match MODS.iter().find(|(name, _)| *name == part) {
                        Some((_, bit)) => mods |= bit,
                        None => code = part.parse().ok().filter(|c| *c != NO_KEY)?,
                    }
                }
                let mode = match parts.next() {
                    Some(name) => MODES.iter().find(|(n, _)| *n == name)?.1,
                    None => Mode::Hold,
                };
                (code != NO_KEY || mods != 0).then_some(Binding::Key { code, mods, mode })
            }
            _ => None,
        }
    }

    fn text(&self) -> String {
        match *self {
            Binding::None => "none".into(),
            Binding::Mouse(i) => format!("mouse:{}", MOUSE[i]),
            Binding::Lock(i) => format!("lock:{}", MOUSE[i]),
            Binding::Key { code, mods, mode } => {
                let mut combo: Vec<String> =
                    MODS.iter().filter(|(_, bit)| mods & bit != 0).map(|(n, _)| n.to_string()).collect();
                if code != NO_KEY {
                    combo.push(code.to_string());
                }
                let mode = MODES.iter().find(|(_, m)| *m == mode).unwrap().0;
                format!("key:{}:{}", combo.join("+"), mode)
            }
        }
    }
}

const DEFAULT_BINDS: [&str; 17] = [
    "mouse:left",           // south (B on the Pro 2)
    "mouse:right",          // east (A)
    "lock:left",            // west (Y)
    "key:176:tap_both",     // north (X): dictation, hold to talk
    "key:126:hold",         // d-pad: arrow keys
    "key:125:hold",
    "key:123:hold",
    "key:124:hold",
    "key:cmd+shift+48:sticky", // L: previous app
    "key:cmd+48:sticky",       // R: next app
    "none",
    "none",
    "none",
    "none",
    "none",
    "none",
    "none",
];

#[derive(Clone, Copy)]
pub struct Config {
    pub values: [f64; FIELDS.len()],
    pub binds: [Binding; BUTTONS.len()],
}

impl std::ops::Index<usize> for Config {
    type Output = f64;
    fn index(&self, i: usize) -> &f64 {
        &self.values[i]
    }
}

pub fn defaults() -> Config {
    let mut values = [0.0; FIELDS.len()];
    for (v, f) in values.iter_mut().zip(&FIELDS) {
        *v = f.def;
    }
    Config { values, binds: DEFAULT_BINDS.map(|b| Binding::parse(b).unwrap()) }
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/gamemouse/config.toml")
}

/// Sets one value by key, clamped to its range. Unknown keys and bad values are ignored.
fn set(c: &mut Config, key: &str, value: &str) {
    if let Some(button) = key.strip_prefix("button_") {
        let slot = BUTTONS.iter().position(|b| *b == button);
        if let (Some(i), Some(b)) = (slot, Binding::parse(value.trim_matches('"'))) {
            c.binds[i] = b;
        }
        return;
    }
    let Some(i) = FIELDS.iter().position(|f| f.key == key) else { return };
    let v = match value {
        "true" => 1.0,
        "false" => 0.0,
        s => match s.parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => return,
        },
    };
    c.values[i] = v.clamp(FIELDS[i].min, FIELDS[i].max);
}

/// Applies `key<sep>value` pairs. Works for both TOML lines (`=`) and the
/// members of a flat JSON object (`:`), since no value is a string.
fn apply<'a>(c: &mut Config, items: impl Iterator<Item = &'a str>, sep: char) {
    for item in items {
        let item = item.split('#').next().unwrap_or("");
        if let Some((k, v)) = item.split_once(sep) {
            set(c, k.trim().trim_matches('"'), v.trim());
        }
    }
}

pub fn apply_json(c: &mut Config, body: &str) {
    let inner = body.trim().trim_start_matches('{').trim_end_matches('}');
    apply(c, inner.split(','), ':');
}

pub fn load() -> Config {
    let mut c = defaults();
    if let Ok(text) = std::fs::read_to_string(path()) {
        apply(&mut c, text.lines(), '=');
    }
    c
}

fn fmt(i: usize, v: f64) -> String {
    if FIELDS[i].boolean { (v != 0.0).to_string() } else { v.to_string() }
}

pub fn save(c: &Config) -> std::io::Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut out = String::from("# GameMouse settings. Edit here or in the config page.\n");
    for (i, f) in FIELDS.iter().enumerate() {
        out += &format!("{} = {}\n", f.key, fmt(i, c[i]));
    }
    out += "\n# Buttons: none, mouse:left|right|middle, lock:left|right|middle,\n";
    out += "# or key:<modifiers+>keycode:<hold|tap|tap_both|sticky>, e.g. key:cmd+shift+48:sticky\n";
    for (name, b) in BUTTONS.iter().zip(&c.binds) {
        out += &format!("button_{name} = \"{}\"\n", b.text());
    }
    std::fs::write(p, out)
}

pub fn to_json(c: &Config) -> String {
    let mut items: Vec<String> =
        FIELDS.iter().enumerate().map(|(i, f)| format!("\"{}\":{}", f.key, fmt(i, c[i]))).collect();
    for (name, b) in BUTTONS.iter().zip(&c.binds) {
        items.push(format!("\"button_{name}\":\"{}\"", b.text()));
    }
    format!("{{{}}}", items.join(","))
}
