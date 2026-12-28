//! Asks KDE whether every monitor is off. Any doubt counts as "in use".
use std::{
    collections::HashSet,
    ffi::OsString,
    io::Read,
    os::unix::net::UnixStream,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_millis(1500);

/// True only for a complete report in which every screen is off.
fn all_off(report: &str) -> bool {
    let mut seen = HashSet::new();
    let valid = report.lines().all(|line| {
        line.strip_prefix("dpms mode for screen ")
            .and_then(|l| l.rsplit_once(": "))
            .is_some_and(|(screen, mode)| mode == "off" && seen.insert(screen))
    });
    valid && !seen.is_empty()
}

/// Name of a Wayland socket that accepts connections, trying `preferred` first.
///
/// The service can start at boot, before the desktop, so WAYLAND_DISPLAY may be missing for its
/// whole life. Without a live socket KDE's tool aborts, so it must not be started at all.
fn display(runtime: &Path, preferred: Option<OsString>) -> Option<OsString> {
    let mut found: Vec<OsString> = std::fs::read_dir(runtime)
        .ok()?
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| n.to_str().is_some_and(|n| n.starts_with("wayland-") && !n.ends_with(".lock")))
        .collect();
    found.sort();
    preferred.into_iter().chain(found).find(|n| UnixStream::connect(runtime.join(n)).is_ok())
}

pub fn asleep(runtime: &Path) -> bool {
    display(runtime, std::env::var_os("WAYLAND_DISPLAY"))
        .and_then(|d| ask("/usr/bin/kscreen-doctor", &["--dpms", "show"], &d, TIMEOUT))
        .is_some_and(|r| all_off(&r))
}

fn ask(program: &str, args: &[&str], display: &OsString, timeout: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8")
        .env("WAYLAND_DISPLAY", display)
        .env("QT_QPA_PLATFORM", "wayland")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    // The report is a few lines, far below the pipe capacity, so waiting first cannot block it.
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut report = String::new();
    child.stdout.take()?.take(65_536).read_to_string(&mut report).ok()?;
    status.success().then_some(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_all_off_report_means_asleep() {
        let line = |s: &str, m: &str| format!("dpms mode for screen {s}: {m}\n");
        assert!(all_off(&(line("DP-1", "off") + &line("HDMI-A-1", "off"))));
        assert!(!all_off(&(line("DP-1", "off") + &line("HDMI-A-1", "on"))));
        assert!(!all_off(&(line("DP-1", "off") + &line("DP-1", "off"))));
        assert!(!all_off(&(line("DP-1", "off") + "something else\n")));
        assert!(!all_off(""));
    }

    #[test]
    fn failures_and_timeouts_give_no_report() {
        let d = OsString::from("wayland-0");
        assert_eq!(ask("/bin/echo", &["hi"], &d, TIMEOUT).as_deref(), Some("hi\n"));
        assert_eq!(ask("/bin/false", &[], &d, TIMEOUT), None);
        assert_eq!(ask("/nonexistent", &[], &d, TIMEOUT), None);
        let start = Instant::now();
        assert_eq!(ask("/bin/sleep", &["5"], &d, Duration::from_millis(100)), None);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn finds_the_desktop_even_when_the_service_started_before_it() {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("panel-wl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(display(&dir, None), None);
        drop(UnixListener::bind(dir.join("wayland-0")).unwrap()); // stale socket file
        std::fs::write(dir.join("wayland-1.lock"), "").unwrap();
        assert_eq!(display(&dir, Some("wayland-0".into())), None);
        let _live = UnixListener::bind(dir.join("wayland-1")).unwrap();
        assert_eq!(display(&dir, None), Some("wayland-1".into()));
        assert_eq!(display(&dir, Some("wayland-0".into())), Some("wayland-1".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
