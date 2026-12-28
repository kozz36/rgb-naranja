//! Asks KDE whether every monitor is off. Any doubt counts as "in use".
use std::{
    collections::HashSet,
    io::Read,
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

pub fn asleep() -> bool {
    ask("/usr/bin/kscreen-doctor", &["--dpms", "show"], TIMEOUT).is_some_and(|r| all_off(&r))
}

fn ask(program: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8")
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
        assert_eq!(ask("/bin/echo", &["hi"], TIMEOUT).as_deref(), Some("hi\n"));
        assert_eq!(ask("/bin/false", &[], TIMEOUT), None);
        assert_eq!(ask("/nonexistent", &[], TIMEOUT), None);
        let start = Instant::now();
        assert_eq!(ask("/bin/sleep", &["5"], Duration::from_millis(100)), None);
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
