# thermalright-panel

Ultralight dashboard for the Thermalright 1600×720 OLED panel: CPU, GPU and RAM readings
around a picture whose own tones follow the text colour. No Qt and no OpenGL.

```sh
cargo build --release
target/release/thermalright-panel run                    # drive the panel until Ctrl+C
target/release/thermalright-panel preview frame.png 20   # 20 s of real sensor data, one PNG
target/release/thermalright-panel bench                  # cost per frame
cargo test --release
```

`run` sends one frame per second. It refuses to start while another dashboard holds the lock,
shows black while KDE reports every monitor off, and leaves the panel black when it stops.
A USB error ends it with a non-zero exit, so that a supervisor can restart it.
`preview` and `bench` never open the USB device.

Needs `libusb`, `libturbojpeg` and the DejaVu Sans fonts. GPU readings need an NVIDIA driver with NVML.
A sensor that is missing shows a dash.

## Install as a user service

It replaces the Python service, which stays installed but disabled.

```sh
install -Dm755 target/release/thermalright-panel ~/.local/bin/thermalright-panel
install -Dm644 thermalright-panel.service ~/.config/systemd/user/thermalright-panel.service
systemctl --user daemon-reload
systemctl --user disable --now thermalright-dashboard
systemctl --user enable --now thermalright-panel
```

Go back to the Python service:

```sh
systemctl --user disable --now thermalright-panel
systemctl --user enable --now thermalright-dashboard
```

After changing the settings, run `systemctl --user restart thermalright-panel`.

## Colour and burn-in

- The text turns through the RGB wheel. The gold of the picture follows it and the blue-grey
  figure takes the negative. The figure passes through white three times per turn.
- The picture drifts sideways and every text block follows its own slow path.
  The big temperatures travel further, because their strokes are wider.

## Settings

Optional file `~/.config/rgb-naranja/panel.conf`, or `--config FILE`. Defaults:

```ini
# one full colour turn
wheel_seconds = 600
# percent
saturation = 85
# strength of the white pass, percent
white = 85
# picture, percent
brightness = 62
# visibility of the wall, percent
wall = 17
# picture size, percent; smaller shows more of the body
zoom = 78
# horizontal position of the face, percent
focus = 50
# pixels, up to 60
image_drift = 36
# pixels, up to 16
text_drift = 12
mirror = false
title = MASTER
```

## Lights off with the monitors

`standby_command` is a shell command. It gets `off` once the monitors have been off for about
10 seconds and `on` when they wake (and once when the program starts). A command that fails
runs up to four times. The repository script turns every
OpenRGB light black and restores it, unless `rgb-toggle.sh` had already switched the lights off:

```ini
standby_command = /path/to/rgb-naranja/scripts/rgb-standby.sh
```

To install it apart from the repository, copy `rgb-off.sh`, `apply-naranja.sh` and
`restore_gen1.py` next to it, or set `RGB_SCRIPTS` to their folder in the same command.
Its test: `python3 -m unittest discover tests`.

## Files

`art`, `mask`, `font` and `font_bold`
take file paths. The picture is not in this repository; by default it is read from
`~/.local/share/rgb-naranja/panel/` (`art_wide.jpg`, and `mask_wide.png` where red marks the
figure and green the back of the throne). `face` is the column of the face in that file (1193).
