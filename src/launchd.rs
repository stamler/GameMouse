//! Running the background task through launchd: start, stop, and start at login.
//!
//! One launch agent file describes the task. It is always present once the
//! task has been started; its RunAtLoad flag decides whether login starts it.

use std::path::PathBuf;
use std::process::Command;

const LABEL: &str = "local.gamemouse.agent";

fn plist_path() -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join(format!("Library/LaunchAgents/{LABEL}.plist"))
}

fn domain() -> String {
    format!("gui/{}", unsafe { libc::getuid() })
}

fn launchctl(args: &[&str]) -> bool {
    Command::new("/bin/launchctl").args(args).output().is_ok_and(|o| o.status.success())
}

/// Whether the task has ever been set up on this Mac.
pub fn installed() -> bool {
    plist_path().exists()
}

pub fn login_enabled() -> bool {
    std::fs::read_to_string(plist_path()).is_ok_and(|p| p.contains("<key>RunAtLoad</key><true/>"))
}

/// Writes the launch agent, pointing at this very executable.
pub fn set_login(on: bool) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    let home = std::env::var("HOME").unwrap_or_default().replace('&', "&amp;").replace('<', "&lt;");
    let path = plist_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // KeepAlive restarts the task after a crash, but not after a clean stop.
    std::fs::write(
        path,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array><string>{exe}</string><string>--agent</string></array>
    <key>RunAtLoad</key><{on}/>
    <key>KeepAlive</key>
    <dict><key>SuccessfulExit</key><false/></dict>
    <key>ProcessType</key><string>Interactive</string>
    <key>StandardOutPath</key><string>{home}/Library/Logs/GameMouse.log</string>
    <key>StandardErrorPath</key><string>{home}/Library/Logs/GameMouse.log</string>
</dict>
</plist>
"#
        ),
    )
}

pub fn start() {
    // Rewrite the file so it always points at the app as currently installed.
    if set_login(login_enabled()).is_err() {
        return;
    }
    let target = format!("{}/{LABEL}", domain());
    if !launchctl(&["print", &target]) {
        launchctl(&["bootstrap", &domain(), &plist_path().to_string_lossy()]);
    }
    launchctl(&["kickstart", &target]);
}

pub fn stop() {
    launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
}
