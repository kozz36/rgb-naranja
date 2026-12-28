//! Readings from /proc, /sys and NVML. Every value is optional: a sensor that is absent
//! or fails gives `None` and is tried again on the next sample.
use nvml_wrapper::{Nvml, enum_wrappers::device::TemperatureSensor};
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

/// Seconds shown in the temperature graphs, at one sample per second.
pub const HISTORY: usize = 300;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unit {
    pub temperature: Option<f32>,
    /// Percent.
    pub load: Option<f32>,
    pub watts: Option<f32>,
    /// Oldest first.
    pub history: VecDeque<f32>,
}

impl Unit {
    fn remember(&mut self) {
        if let Some(t) = self.temperature {
            if self.history.len() == HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(t);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    pub cpu: Unit,
    pub gpu: Unit,
    /// Used and total GiB.
    pub ram: Option<(f32, f32)>,
}

pub struct Sensors {
    root: PathBuf,
    cpu_temperature: Option<PathBuf>,
    nvml: Option<Nvml>,
    cpu_ticks: Option<(u64, u64)>,
    energy: Option<(Instant, u64)>,
    pub readings: Readings,
}

fn number(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// (busy, total) ticks from the first line of /proc/stat.
fn ticks(stat: &str) -> Option<(u64, u64)> {
    let mut fields = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace();
    let mut v = [0u64; 8]; // guest time is already part of user time
    for slot in &mut v {
        *slot = fields.next()?.parse().ok()?;
    }
    let total = v.iter().sum();
    Some((total - v[3] - v[4], total))
}

fn memory(text: &str) -> Option<(f32, f32)> {
    let kib = |key: &str| -> Option<f32> {
        text.lines().find_map(|l| l.strip_prefix(key))?.split_whitespace().next()?.parse().ok()
    };
    let (total, available) = (kib("MemTotal:")?, kib("MemAvailable:")?);
    Some(((total - available) / 1_048_576.0, total / 1_048_576.0))
}

impl Sensors {
    pub fn new() -> Self {
        Self::at(Path::new("/"), Nvml::init().ok())
    }

    fn at(root: &Path, nvml: Option<Nvml>) -> Self {
        Self {
            root: root.into(),
            cpu_temperature: None,
            nvml,
            cpu_ticks: None,
            energy: None,
            readings: Readings::default(),
        }
    }

    fn find_cpu_temperature(&self) -> Option<PathBuf> {
        fs::read_dir(self.root.join("sys/class/hwmon")).ok()?.flatten().map(|e| e.path()).find_map(|p| {
            let name = fs::read_to_string(p.join("name")).ok()?;
            matches!(name.trim(), "k10temp" | "coretemp").then(|| p.join("temp1_input"))
        })
    }

    pub fn sample(&mut self) -> &Readings {
        if self.cpu_temperature.is_none() {
            self.cpu_temperature = self.find_cpu_temperature();
        }
        let temperature = self.cpu_temperature.as_deref().and_then(number).map(|t| t as f32 / 1000.0);
        if temperature.is_none() {
            self.cpu_temperature = None; // hwmon numbers can change; search again next time
        }

        let now = fs::read_to_string(self.root.join("proc/stat")).ok().as_deref().and_then(ticks);
        let load = match (self.cpu_ticks, now) {
            (Some(a), Some(b)) if b.1 > a.1 => {
                Some(b.0.saturating_sub(a.0) as f32 * 100.0 / (b.1 - a.1) as f32)
            }
            _ => None,
        };
        self.cpu_ticks = now;

        let energy = number(&self.root.join("sys/class/powercap/intel-rapl:0/energy_uj"))
            .map(|joules| (Instant::now(), joules));
        let watts = match (self.energy, energy) {
            // The counter wraps around now and then; that single sample has no reading.
            (Some(a), Some(b)) if b.1 >= a.1 && b.0 > a.0 => {
                Some((b.1 - a.1) as f32 / 1e6 / (b.0 - a.0).as_secs_f32())
            }
            _ => None,
        };
        self.energy = energy;

        let r = &mut self.readings;
        (r.cpu.temperature, r.cpu.load, r.cpu.watts) = (temperature, load, watts);
        r.cpu.remember();
        r.ram = fs::read_to_string(self.root.join("proc/meminfo")).ok().as_deref().and_then(memory);

        let device = self.nvml.as_ref().and_then(|n| n.device_by_index(0).ok());
        r.gpu.temperature = device.as_ref().and_then(|d| d.temperature(TemperatureSensor::Gpu).ok()).map(|t| t as f32);
        r.gpu.load = device.as_ref().and_then(|d| d.utilization_rates().ok()).map(|u| u.gpu as f32);
        r.gpu.watts = device.as_ref().and_then(|d| d.power_usage().ok()).map(|p| p as f32 / 1000.0);
        r.gpu.remember();
        &self.readings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn reads_a_host_and_survives_a_sensor_that_disappears() {
        let root = std::env::temp_dir().join(format!("panel-sensors-{}", std::process::id()));
        write(&root, "sys/class/hwmon/hwmon0/name", "nvme\n");
        write(&root, "sys/class/hwmon/hwmon0/temp1_input", "99000\n");
        write(&root, "sys/class/hwmon/hwmon4/name", "k10temp\n");
        write(&root, "sys/class/hwmon/hwmon4/temp1_input", "58250\n");
        write(&root, "proc/stat", "cpu  100 0 100 700 100 0 0 0 0 0\n");
        write(&root, "proc/meminfo", "MemTotal: 33554432 kB\nMemFree: 1 kB\nMemAvailable: 25165824 kB\n");
        write(&root, "sys/class/powercap/intel-rapl:0/energy_uj", "1000000\n");
        let mut s = Sensors::at(&root, None);
        let first = s.sample().clone();
        assert_eq!(first.cpu.temperature, Some(58.25));
        assert_eq!((first.cpu.load, first.cpu.watts), (None, None));
        assert_eq!(first.ram, Some((8.0, 32.0)));
        assert_eq!(first.gpu, Unit::default());

        write(&root, "proc/stat", "cpu  130 0 120 740 110 0 0 0 0 0\n");
        write(&root, "sys/class/powercap/intel-rapl:0/energy_uj", "3000000\n");
        let second = s.sample().clone();
        assert_eq!(second.cpu.load, Some(50.0));
        assert!(second.cpu.watts.unwrap() > 0.0);
        assert_eq!(second.cpu.history, [58.25, 58.25]);

        // Counter wrap and a lost sensor.
        write(&root, "sys/class/powercap/intel-rapl:0/energy_uj", "5\n");
        fs::remove_file(root.join("sys/class/hwmon/hwmon4/temp1_input")).unwrap();
        let third = s.sample().clone();
        assert_eq!((third.cpu.temperature, third.cpu.watts), (None, None));
        assert_eq!(third.cpu.history.len(), 2);
        write(&root, "sys/class/hwmon/hwmon4/temp1_input", "60000\n");
        assert_eq!(s.sample().cpu.temperature, Some(60.0));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn history_keeps_only_the_last_five_minutes() {
        let mut u = Unit::default();
        for i in 0..HISTORY + 5 {
            u.temperature = Some(i as f32);
            u.remember();
        }
        assert_eq!((u.history.len(), u.history[0]), (HISTORY, 5.0));
    }
}
