//! Runs the user's command with `off` when the monitors stay off, and with `on` when they wake.
use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// Monitors that come back at once should not make the lights flicker.
const DELAY: Duration = Duration::from_secs(10);

pub struct Standby {
    command: String,
    since: Option<Instant>,
    /// Last state handed to the command. Unknown at start, so lights left dark by an earlier run return.
    applied: Option<bool>,
    child: Option<Child>,
}

impl Standby {
    pub fn new(command: String) -> Self {
        Self { command, since: None, applied: None, child: None }
    }

    /// Never blocks. Commands run one at a time, so a late `off` cannot undo an `on`.
    pub fn update(&mut self, asleep: bool, now: Instant) {
        if self.command.is_empty() {
            return;
        }
        if asleep {
            self.since.get_or_insert(now);
        } else {
            self.since = None;
        }
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(None) => return,
                Ok(Some(status)) if !status.success() => eprintln!("standby command: {status}"),
                Err(e) => eprintln!("standby command: {e}"),
                _ => {}
            }
            self.child = None;
        }
        let dark = match self.since {
            Some(since) if now.duration_since(since) < DELAY => return,
            since => since.is_some(),
        };
        if self.applied == Some(dark) {
            return;
        }
        self.applied = Some(dark);
        self.child = Command::new("/bin/sh")
            .args(["-c", &format!("{} \"$@\"", self.command), "sh", if dark { "off" } else { "on" }])
            .stdin(Stdio::null())
            .spawn()
            .inspect_err(|e| eprintln!("standby command: {e}"))
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finish(s: &mut Standby) {
        if let Some(c) = &mut s.child {
            c.wait().unwrap();
        }
    }

    #[test]
    fn runs_off_after_the_delay_and_on_at_once_one_at_a_time() {
        let log = std::env::temp_dir().join(format!("panel-standby-{}", std::process::id()));
        let _ = std::fs::remove_file(&log);
        let read = || std::fs::read_to_string(&log).unwrap_or_default();
        let mut s = Standby::new(format!("f() {{ sleep 0.1; echo \"$1\" >> '{}'; }}; f", log.display()));
        let t = Instant::now();
        let at = |n| t + Duration::from_secs(n);
        s.update(false, at(0)); // restores after an earlier run
        finish(&mut s);
        s.update(false, at(1));
        s.update(true, at(2));
        s.update(false, at(8)); // a short standby is ignored
        s.update(true, at(9));
        s.update(true, at(18));
        assert!(s.child.is_none());
        assert_eq!(read(), "on\n");
        s.update(true, at(19));
        s.update(false, at(20)); // `off` is still running: `on` waits
        assert_eq!(s.applied, Some(true));
        finish(&mut s);
        s.update(false, at(21));
        finish(&mut s);
        s.update(false, at(22));
        assert_eq!(read(), "on\noff\non\n");
        std::fs::remove_file(&log).unwrap();
    }

    #[test]
    fn does_nothing_without_a_command() {
        let mut s = Standby::new(String::new());
        s.update(false, Instant::now());
        assert!(s.child.is_none() && s.applied.is_none());
    }
}
