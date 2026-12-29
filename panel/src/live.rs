//! The live loop: one frame per second until a signal, a time limit or a USB error.
use crate::{HEIGHT, WIDTH, clock, cpu_time, jpeg::Encoder, monitors, scene::Scene, sensors::Sensors, standby::Standby, unix_time, usb};
use std::{
    fs::{File, OpenOptions},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const PERIOD: Duration = Duration::from_secs(1);
/// Asking KDE costs more than drawing a frame, so it is done less often.
const MONITOR_POLL: Duration = Duration::from_secs(5);

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn request_stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn catch_signals() {
    // SAFETY: the handler only stores to an atomic. SA_RESTART is not set, so a signal ends the sleep.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = request_stop as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
    }
}

/// Unlike `thread::sleep`, returns early when a signal arrives.
fn sleep(time: Duration) {
    let t = libc::timespec { tv_sec: time.as_secs() as _, tv_nsec: time.subsec_nanos() as _ };
    // SAFETY: `t` is a valid timespec; the remaining time is not requested.
    unsafe { libc::nanosleep(&t, std::ptr::null_mut()) };
}

/// The same lock as the Python service, so only one of them can use the panel.
fn lock(directory: &Path) -> Result<File, String> {
    let path = directory.join("thermalright-dashboard.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // SAFETY: the descriptor is open for as long as `file` lives.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("another Thermalright dashboard is already running".into());
    }
    Ok(file)
}

/// Turns an RGBA frame by 180 degrees.
fn turn(rgba: &mut [u8]) {
    rgba.as_chunks_mut::<4>().0.reverse();
}

pub fn run(mut scene: Scene, standby_command: String, limit: Option<Duration>) -> Result<(), String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).ok_or("XDG_RUNTIME_DIR is not set")?;
    let _lock = lock(&runtime)?;
    catch_signals();
    let mut standby = Standby::new(standby_command);
    // Before the panel: after a USB error during standby the lights must still come back.
    if !monitors::asleep(&runtime) {
        standby.update(false, Instant::now());
    }
    let result = drive(&mut scene, &mut standby, &runtime, limit);
    if result.is_err() {
        standby.finish();
    }
    result
}

fn drive(scene: &mut Scene, standby: &mut Standby, runtime: &Path, limit: Option<Duration>) -> Result<(), String> {
    let mut encoder = Encoder::new()?;
    let black = encoder.encode(&[0, 0, 0, 255].repeat(WIDTH * HEIGHT), WIDTH, HEIGHT)?.to_vec();
    let mut sensors = Sensors::new();
    let mut panel = usb::Panel::connect(usb::UsbLink::open()?)?;
    eprintln!("panel connected: variant {}, turned {}", panel.variant, panel.upside_down());

    let (start, cpu) = (Instant::now(), cpu_time());
    let (mut next, mut poll, mut asleep, mut frames) = (start, start, false, 0u32);
    let mut sending = Duration::ZERO;
    while !STOP.load(Ordering::Relaxed) && limit.is_none_or(|l| start.elapsed() < l) {
        if Instant::now() >= poll {
            let state = monitors::asleep(runtime);
            if state != asleep {
                eprintln!("{}", if state { "monitors off: panel black" } else { "monitors on" });
            }
            asleep = state;
            standby.update(asleep, Instant::now());
            poll = Instant::now() + MONITOR_POLL;
        }
        sensors.sample();
        let jpeg = if asleep {
            &black[..]
        } else {
            let frame = scene.draw(unix_time(), &clock(), &sensors.readings);
            if panel.upside_down() {
                turn(frame);
            }
            encoder.encode(frame, WIDTH, HEIGHT)?
        };
        let sent = Instant::now();
        panel.send(jpeg)?;
        sending += sent.elapsed();
        frames += 1;
        next += PERIOD;
        let now = Instant::now();
        if next > now {
            sleep(next - now);
        } else {
            next = now; // after a suspend or a slow moment, do not try to catch up
        }
    }
    panel.send(&black)?;
    let (wall, used) = (start.elapsed().as_secs_f64(), (cpu_time() - cpu).as_secs_f64());
    eprintln!(
        "stopped: {frames} frames in {wall:.0} s, {:.1} ms per send, {:.2}% of one core (without the KDE queries)",
        sending.as_secs_f64() * 1e3 / f64::from(frames.max(1)),
        used * 100.0 / wall
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_program_can_hold_the_lock() {
        let dir = std::env::temp_dir().join(format!("panel-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = lock(&dir).unwrap();
        assert_eq!(lock(&dir).unwrap_err(), "another Thermalright dashboard is already running");
        drop(first);
        assert!(lock(&dir).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn turning_keeps_the_channel_order() {
        let mut frame = [1, 2, 3, 4, 5, 6, 7, 8];
        turn(&mut frame);
        assert_eq!(frame, [5, 6, 7, 8, 1, 2, 3, 4]);
    }
}
