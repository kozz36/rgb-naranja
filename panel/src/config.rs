//! Settings: `key = value` lines, `#` comments. Unknown keys are errors, so typos are visible.
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Seconds for one full turn of the colour wheel.
    pub wheel_seconds: f64,
    /// Percentages, 0 to 100.
    pub saturation: f32,
    pub white: f32,
    pub brightness: f32,
    pub wall: f32,
    /// Picture size, percent of its own pixels.
    pub zoom: f32,
    /// Column of the face in the picture file.
    pub face: f32,
    /// Horizontal position of the face, percent of the panel width.
    pub focus: f32,
    /// Drift amplitudes in pixels.
    pub image_drift: f32,
    pub text_drift: f32,
    pub mirror: bool,
    pub title: String,
    /// Shell command, called with `off` or `on` as the monitors sleep and wake. Empty: none.
    pub standby_command: String,
    pub art: PathBuf,
    pub mask: PathBuf,
    pub font: PathBuf,
    pub font_bold: PathBuf,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

impl Default for Config {
    fn default() -> Self {
        let data = home().join(".local/share/rgb-naranja/panel");
        let fonts = PathBuf::from("/usr/share/fonts/TTF");
        Self {
            wheel_seconds: 600.0,
            saturation: 85.0,
            white: 85.0,
            brightness: 62.0,
            wall: 17.0,
            zoom: 78.0,
            face: 1193.0,
            focus: 50.0,
            image_drift: 36.0,
            text_drift: 12.0,
            mirror: false,
            title: "MASTER".into(),
            standby_command: String::new(),
            art: data.join("art_wide.jpg"),
            mask: data.join("mask_wide.png"),
            font: fonts.join("DejaVuSans.ttf"),
            font_bold: fonts.join("DejaVuSans-Bold.ttf"),
        }
    }
}

impl Config {
    pub fn default_path() -> PathBuf {
        home().join(".config/rgb-naranja/panel.conf")
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut c = Self::default();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let at = |m: String| format!("line {}: {m}", i + 1);
            let (key, value) =
                line.split_once('=').ok_or_else(|| at("expected `key = value`".into()))?;
            let (key, value) = (key.trim(), value.trim());
            let number = |low: f32, high: f32| -> Result<f32, String> {
                let n: f32 = value.parse().map_err(|_| at(format!("{key} must be a number")))?;
                if (low..=high).contains(&n) {
                    Ok(n)
                } else {
                    Err(at(format!("{key} must be between {low} and {high}")))
                }
            };
            match key {
                "wheel_seconds" => c.wheel_seconds = number(10.0, 86_400.0)?.into(),
                "saturation" => c.saturation = number(0.0, 100.0)?,
                "white" => c.white = number(0.0, 100.0)?,
                "brightness" => c.brightness = number(0.0, 100.0)?,
                "wall" => c.wall = number(0.0, 100.0)?,
                "zoom" => c.zoom = number(20.0, 200.0)?,
                "face" => c.face = number(0.0, 8192.0)?,
                "focus" => c.focus = number(0.0, 100.0)?,
                "image_drift" => c.image_drift = number(0.0, 60.0)?,
                "text_drift" => c.text_drift = number(0.0, 16.0)?,
                "mirror" => {
                    c.mirror =
                        value.parse().map_err(|_| at("mirror must be true or false".into()))?
                }
                "title" => c.title = value.into(),
                "standby_command" => c.standby_command = value.into(),
                "art" => c.art = value.into(),
                "mask" => c.mask = value.into(),
                "font" => c.font = value.into(),
                "font_bold" => c.font_bold = value.into(),
                _ => return Err(at(format!("unknown setting `{key}`"))),
            }
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_and_keeps_defaults_for_the_rest() {
        let c = Config::parse("# note\n\nfocus = 42\nmirror=true\ntitle = LAB\nstandby_command = A=1 x.sh\n").unwrap();
        assert_eq!((c.focus, c.mirror, c.title.as_str()), (42.0, true, "LAB"));
        assert_eq!(c.standby_command, "A=1 x.sh");
        assert_eq!(c.wheel_seconds, Config::default().wheel_seconds);
    }

    #[test]
    fn rejects_typos_and_out_of_range_values_with_the_line() {
        assert_eq!(Config::parse("\nfocuss = 4").unwrap_err(), "line 2: unknown setting `focuss`");
        assert_eq!(
            Config::parse("text_drift = 90").unwrap_err(),
            "line 1: text_drift must be between 0 and 16"
        );
        assert_eq!(Config::parse("focus = NaN").unwrap_err(), "line 1: focus must be between 0 and 100");
    }
}
