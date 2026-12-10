//! Posting synthetic mouse and keyboard events through CoreGraphics.

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::display::CGDisplay;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
    ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::{CGPoint, CGRect};
use std::time::{Duration, Instant};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> u8;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

/// Whether macOS lets this process post input events. With `prompt`, macOS
/// shows its own dialog pointing the user at the right settings pane.
pub fn accessibility_trusted(prompt: bool) -> bool {
    unsafe {
        if !prompt {
            return AXIsProcessTrusted() != 0;
        }
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let opts = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
        AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef()) != 0
    }
}

const DOUBLE_CLICK: Duration = Duration::from_millis(500);

pub struct Output {
    src: Option<CGEventSource>,
    /// Mouse buttons currently held down by us: left, right, middle.
    pub down: [bool; 3],
    /// Click count (1 = single, 2 = double...) of the current/last press.
    clicks: [i64; 3],
    last_down: [Option<(Instant, CGPoint)>; 3],
    /// Sub-pixel motion carried to the next tick.
    frac: (f64, f64),
    /// Sub-pixel scrolling carried to the next tick.
    scroll_frac: (f64, f64),
    bounds: Option<(CGRect, Instant)>,
}

impl Output {
    pub fn new() -> Self {
        Output {
            src: CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok(),
            down: [false; 3],
            clicks: [1; 3],
            last_down: [None; 3],
            frac: (0.0, 0.0),
            scroll_frac: (0.0, 0.0),
            bounds: None,
        }
    }

    fn pos(&self) -> Option<CGPoint> {
        CGEvent::new(self.src.clone()?).ok().map(|e| e.location())
    }

    /// Bounding box of all displays, refreshed every couple of seconds.
    fn bounds(&mut self) -> Option<CGRect> {
        if let Some((r, t)) = self.bounds {
            if t.elapsed() < Duration::from_secs(2) {
                return Some(r);
            }
        }
        let ids = CGDisplay::active_displays().ok()?;
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for id in ids {
            let b = CGDisplay::new(id).bounds();
            x0 = x0.min(b.origin.x);
            y0 = y0.min(b.origin.y);
            x1 = x1.max(b.origin.x + b.size.width);
            y1 = y1.max(b.origin.y + b.size.height);
        }
        if x0 > x1 {
            return None;
        }
        let r = CGRect::new(&CGPoint::new(x0, y0), &core_graphics::geometry::CGSize::new(x1 - x0, y1 - y0));
        self.bounds = Some((r, Instant::now()));
        Some(r)
    }

    fn post_mouse(&self, kind: CGEventType, at: CGPoint, i: usize, delta: Option<(i64, i64)>) {
        let Some(src) = self.src.clone() else { return };
        let button = [CGMouseButton::Left, CGMouseButton::Right, CGMouseButton::Center][i];
        let Ok(ev) = CGEvent::new_mouse_event(src, kind, at, button) else { return };
        if !matches!(kind, CGEventType::MouseMoved) {
            ev.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, self.clicks[i]);
        }
        if let Some((dx, dy)) = delta {
            ev.set_integer_value_field(EventField::MOUSE_EVENT_DELTA_X, dx);
            ev.set_integer_value_field(EventField::MOUSE_EVENT_DELTA_Y, dy);
        }
        ev.post(CGEventTapLocation::HID);
    }

    /// Presses or releases a mouse button (0 = left, 1 = right, 2 = middle) at the pointer.
    pub fn set_button(&mut self, i: usize, down: bool) {
        if self.down[i] == down {
            return;
        }
        let Some(at) = self.pos() else { return };
        self.down[i] = down;
        if down {
            let now = Instant::now();
            let repeat = self.last_down[i].is_some_and(|(t, p)| {
                now - t < DOUBLE_CLICK && (p.x - at.x).abs() < 4.0 && (p.y - at.y).abs() < 4.0
            });
            self.clicks[i] = if repeat { self.clicks[i] + 1 } else { 1 };
            self.last_down[i] = Some((now, at));
        }
        let kind = match (i, down) {
            (0, true) => CGEventType::LeftMouseDown,
            (0, false) => CGEventType::LeftMouseUp,
            (1, true) => CGEventType::RightMouseDown,
            (1, false) => CGEventType::RightMouseUp,
            (_, true) => CGEventType::OtherMouseDown,
            (_, false) => CGEventType::OtherMouseUp,
        };
        self.post_mouse(kind, at, i, None);
    }

    /// Moves the pointer by a (possibly fractional) number of pixels.
    /// While a button is held this is a drag, so drag-and-drop works.
    pub fn move_by(&mut self, dx: f64, dy: f64) {
        self.frac.0 += dx;
        self.frac.1 += dy;
        let (ix, iy) = (self.frac.0.trunc(), self.frac.1.trunc());
        if ix == 0.0 && iy == 0.0 {
            return;
        }
        self.frac.0 -= ix;
        self.frac.1 -= iy;
        let Some(mut at) = self.pos() else { return };
        at.x += ix;
        at.y += iy;
        if let Some(b) = self.bounds() {
            at.x = at.x.clamp(b.origin.x, b.origin.x + b.size.width - 1.0);
            at.y = at.y.clamp(b.origin.y, b.origin.y + b.size.height - 1.0);
        }
        let (kind, i) = if self.down[0] {
            (CGEventType::LeftMouseDragged, 0)
        } else if self.down[1] {
            (CGEventType::RightMouseDragged, 1)
        } else if self.down[2] {
            (CGEventType::OtherMouseDragged, 2)
        } else {
            (CGEventType::MouseMoved, 0)
        };
        self.post_mouse(kind, at, i, Some((ix as i64, iy as i64)));
    }

    /// Scrolls whatever is under the pointer by a number of pixels.
    /// Positive values move the content right and down.
    pub fn scroll_by(&mut self, dx: f64, dy: f64) {
        self.scroll_frac.0 += dx;
        self.scroll_frac.1 += dy;
        let (ix, iy) = (self.scroll_frac.0.trunc(), self.scroll_frac.1.trunc());
        if ix == 0.0 && iy == 0.0 {
            return;
        }
        self.scroll_frac.0 -= ix;
        self.scroll_frac.1 -= iy;
        let Some(src) = self.src.clone() else { return };
        if let Ok(ev) = CGEvent::new_scroll_event(src, ScrollEventUnit::PIXEL, 2, iy as i32, ix as i32, 0) {
            ev.post(CGEventTapLocation::HID);
        }
    }

    /// Presses or releases a key. `mods` are the modifiers we are holding, as
    /// `config::MODS` bits; they are added to whatever the real keyboard holds.
    pub fn key(&self, code: u16, down: bool, repeat: bool, mods: u8) {
        const FLAGS: [CGEventFlags; 5] = [
            CGEventFlags::CGEventFlagCommand,
            CGEventFlags::CGEventFlagShift,
            CGEventFlags::CGEventFlagAlternate,
            CGEventFlags::CGEventFlagControl,
            CGEventFlags::CGEventFlagSecondaryFn,
        ];
        let Some(src) = self.src.clone() else { return };
        let Ok(ev) = CGEvent::new_keyboard_event(src, code, down) else { return };
        // Ordinary keys start without fn: the system can be left believing fn
        // is held (seen after dictation), and Cmd+fn+Tab is not the app
        // switcher. Function, navigation and media keys (96 and up, which
        // includes the dictation key) need the fn flag they are created with.
        let mut flags = ev.get_flags();
        if code < 96 {
            flags.remove(CGEventFlags::CGEventFlagSecondaryFn);
        }
        for (m, flag) in FLAGS.iter().enumerate() {
            if mods & 1 << m != 0 {
                flags |= *flag;
            }
        }
        // Arrow keys carry these two flags on a real keyboard, and some apps check.
        if (123..=126).contains(&code) {
            flags |= CGEventFlags::CGEventFlagSecondaryFn | CGEventFlags::CGEventFlagNumericPad;
        }
        ev.set_flags(flags);
        if repeat {
            ev.set_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT, 1);
        }
        ev.post(CGEventTapLocation::HID);
    }
}
