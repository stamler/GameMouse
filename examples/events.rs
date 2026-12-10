//! Prints raw controller events for a few seconds. Diagnostic aid.
use gilrs::GilrsBuilder;
use std::time::{Duration, Instant};
fn main() {
    let mut g = GilrsBuilder::new().with_default_filters(false).build().unwrap();
    for (_, p) in g.gamepads() {
        println!("{} | os: {} | mapping: {:?} | uuid {:02x?}", p.name(), p.os_name(), p.mapping_source(), p.uuid());
    }
    let secs = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    let end = Instant::now() + Duration::from_secs(secs);
    let mut n = 0;
    while Instant::now() < end {
        if let Some(e) = g.next_event_blocking(Some(Duration::from_millis(100))) {
            n += 1;
            if n <= 60 { println!("{:?}", e.event); }
            if matches!(e.event, gilrs::EventType::Connected) {
                let p = g.gamepad(e.id);
                println!("{} | os: {} | mapping: {:?}", p.name(), p.os_name(), p.mapping_source());
                for (c, d) in p.state().buttons() { println!("  btn {:?} {:?} -> {:?}", c, d, p.axis_or_btn_name(c)); }
                for (c, d) in p.state().axes() { println!("  axis {:?} {:?} -> {:?}", c, d, p.axis_or_btn_name(c)); }
            }
        }
    }
    println!("{n} events");
}
