//! Ultralight dashboard for the Thermalright 1600x720 OLED panel.
mod art;
mod config;
mod jpeg;
mod live;
mod monitors;
mod scene;
mod sensors;
mod standby;
mod usb;

use config::Config;
use std::{
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const WIDTH: usize = 1600;
pub const HEIGHT: usize = 720;

const HELP: &str = "\
Usage: thermalright-panel [--config FILE] COMMAND

  run [SECONDS]           drive the panel until SIGTERM or Ctrl+C, or for SECONDS
  preview FILE [SECONDS]  sample the sensors for SECONDS (default 3) and write one PNG frame
  bench [FRAMES]          measure the cost of sampling, drawing and JPEG encoding

Only `run` opens the USB panel. It refuses to start while another dashboard is running.
Settings are read from ~/.config/rgb-naranja/panel.conf when it exists.";

fn unix_time() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

fn clock() -> String {
    // SAFETY: both pointers refer to live locals; localtime_r fills `tm`.
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        tm
    };
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

fn load_config(path: Option<PathBuf>) -> Result<Config, String> {
    let explicit = path.is_some();
    let path = path.unwrap_or_else(Config::default_path);
    match std::fs::read_to_string(&path) {
        Ok(text) => Config::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !explicit => Ok(Config::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Without the artwork the readings are still useful, so this only warns.
fn load_scene(config: Config) -> Result<scene::Scene, String> {
    let art = art::Art::load(&config)
        .inspect_err(|e| eprintln!("warning: no background picture: {e}"))
        .ok();
    scene::Scene::new(config, art)
}

fn write_png(path: &Path, rgba: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), WIDTH as u32, HEIGHT as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

fn preview(config: Config, file: &Path, seconds: u32) -> Result<(), String> {
    let mut scene = load_scene(config)?;
    let mut sensors = sensors::Sensors::new();
    sensors.sample();
    for _ in 0..seconds {
        std::thread::sleep(Duration::from_secs(1));
        sensors.sample();
    }
    write_png(file, scene.draw(unix_time(), &clock(), &sensors.readings))
}

fn cpu_time() -> Duration {
    // SAFETY: the pointer refers to a live local.
    let t = unsafe {
        let mut t: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t);
        t
    };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

fn bench(config: Config, frames: u32) -> Result<(), String> {
    let mut scene = load_scene(config)?;
    let mut sensors = sensors::Sensors::new();
    let mut encoder = jpeg::Encoder::new()?;
    let (mut spent, mut bytes) = ([Duration::ZERO; 3], 0);
    let cpu = cpu_time();
    for i in 0..frames {
        let start = Instant::now();
        sensors.sample();
        let sampled = Instant::now();
        let frame = scene.draw(i as f64 * 7.0, "09:41", &sensors.readings);
        let drawn = Instant::now();
        bytes = bytes.max(encoder.encode(frame, WIDTH, HEIGHT)?.len());
        spent[0] += sampled - start;
        spent[1] += drawn - sampled;
        spent[2] += drawn.elapsed();
    }
    let cpu = (cpu_time() - cpu) / frames;
    let [a, b, c] = spent.map(|d| (d / frames).as_secs_f64() * 1e3);
    println!("sample {a:.2} ms, draw {b:.2} ms, encode {c:.2} ms, largest frame {} KiB", bytes / 1024);
    println!("CPU {:.2} ms per frame = {:.2}% of one core at 1 fps", cpu.as_secs_f64() * 1e3, cpu.as_secs_f64() * 100.0);
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = None;
    if args.first().is_some_and(|a| a == "--config") {
        if args.len() < 2 {
            return Err("--config needs a file".into());
        }
        path = Some(PathBuf::from(args.remove(1)));
        args.remove(0);
    }
    let count = |text: Option<&&str>, default: u32| -> Result<u32, String> {
        let n = text.map_or(Ok(default), |t| t.parse()).map_err(|_| "expected a whole number")?;
        if (1..=100_000).contains(&n) { Ok(n) } else { Err("the number must be between 1 and 100000".into()) }
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["preview", file, rest @ ..] if rest.len() < 2 => {
            preview(load_config(path)?, Path::new(file), count(rest.first(), 3)?)
        }
        ["bench", rest @ ..] if rest.len() < 2 => bench(load_config(path)?, count(rest.first(), 200)?),
        ["run", rest @ ..] if rest.len() < 2 => {
            let limit = match rest.first() {
                Some(_) => Some(Duration::from_secs(count(rest.first(), 1)?.into())),
                None => None,
            };
            let config = load_config(path)?;
            let standby_command = config.standby_command.clone();
            live::run(load_scene(config)?, standby_command, limit)
        }
        ["-h" | "--help"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(format!("unknown command or arguments\n\n{HELP}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
