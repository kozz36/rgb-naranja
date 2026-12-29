//! Runs the user's command with `off` when the monitors stay off, and with `on` when they wake.
use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// Monitors that come back at once should not make the lights flicker.
const DELAY: Duration = Duration::from_secs(10);
/// A failing command runs this many times in all before it is left alone until the next change.
const ATTEMPTS: u32 = 4;

pub struct Standby {
    command: String,
    since: Option<Instant>,
    /// Last state handed to the command. Unknown at start, so lights left dark by an earlier run return.
    applied: Option<bool>,
    failures: u32,
    child: Option<Child>,
}

impl Standby {
    pub fn new(command: String) -> Self {
        Self { command, since: None, applied: None, failures: 0, child: None }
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
            let problem = match child.try_wait() {
                Ok(None) => return,
                Ok(Some(status)) => (!status.success()).then(|| status.to_string()),
                Err(e) => Some(e.to_string()),
            };
            self.child = None;
            match problem {
                Some(problem) => self.failed(&problem),
                None => self.failures = 0,
            }
        }
        let dark = match self.since {
            Some(since) if now.duration_since(since) < DELAY => return,
            since => since.is_some(),
        };
        if self.applied == Some(dark) {
            if self.failures == 0 || self.failures >= ATTEMPTS {
                return;
            }
        } else {
            self.failures = 0;
        }
        self.applied = Some(dark);
        let spawned = Command::new("/bin/sh")
            .args(["-c", &format!("{} \"$@\"", self.command), "sh", if dark { "off" } else { "on" }])
            .stdin(Stdio::null())
            .spawn();
        match spawned {
            Ok(child) => self.child = Some(child),
            Err(e) => self.failed(&e.to_string()),
        }
    }

    fn failed(&mut self, problem: &str) {
        self.failures += 1;
        eprintln!("standby command: {problem} (attempt {} of {ATTEMPTS})", self.failures);
    }

    /// Waits for a running command. The supervisor would otherwise kill it with the program.
    pub fn finish(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits, but leaves the result for the next `update`.
    fn wait(s: &mut Standby) {
        if let Some(c) = &mut s.child {
            c.wait().unwrap();
        }
    }

    #[test]
    fn runs_off_after_the_delay_and_on_at_once_one_at_a_time() {
        let log = std::env::temp_dir().join(format!("panel-standby-{}", std::process::id()));
        let _ = std::fs::remove_file(&log);
        let read = || std::fs::read_to_string(&log).unwrap_or_default();
        let mut s = Standby::new(format!(
            "f() {{ while [ $1 = off ] && [ ! -e '{0}.go' ]; do sleep 0.01; done; echo $1 >> '{0}'; }}; f",
            log.display()
        ));
        let t = Instant::now();
        let at = |n| t + Duration::from_secs(n);
        s.update(false, at(0)); // restores after an earlier run
        wait(&mut s);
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
        let go = format!("{}.go", log.display());
        std::fs::write(&go, "").unwrap();
        wait(&mut s);
        s.update(false, at(21));
        wait(&mut s);
        s.update(false, at(22));
        assert_eq!(read(), "on\noff\non\n");
        std::fs::remove_file(&log).unwrap();
        std::fs::remove_file(&go).unwrap();
    }

    #[test]
    fn repeats_a_failed_command_a_few_times_and_starts_over_on_the_next_change() {
        let log = std::env::temp_dir().join(format!("panel-standby-fail-{}", std::process::id()));
        let _ = std::fs::remove_file(&log);
        let mut s = Standby::new(format!("f() {{ echo $1 >> '{}'; [ $1 = off ]; }}; f", log.display()));
        let t = Instant::now();
        let mut step = |asleep, n| {
            s.update(asleep, t + Duration::from_secs(n));
            wait(&mut s);
        };
        (0..8).for_each(|n| step(false, n));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "on\n".repeat(4));
        step(true, 10);
        (20..24).for_each(|n| step(true, n)); // `off` works: once
        (30..38).for_each(|n| step(false, n));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "on\n".repeat(4) + "off\n" + &"on\n".repeat(4));
        std::fs::remove_file(&log).unwrap();
    }

    #[test]
    fn finish_lets_a_running_command_complete() {
        let log = std::env::temp_dir().join(format!("panel-standby-end-{}", std::process::id()));
        let mut s = Standby::new(format!("f() {{ sleep 0.1; echo $1 > '{}'; }}; f", log.display()));
        s.update(false, Instant::now());
        s.finish();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "on\n");
        std::fs::remove_file(&log).unwrap();
    }

    #[test]
    fn does_nothing_without_a_command() {
        let mut s = Standby::new(String::new());
        s.update(false, Instant::now());
        assert!(s.child.is_none() && s.applied.is_none());
    }
}
