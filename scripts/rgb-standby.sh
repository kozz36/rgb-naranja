#!/usr/bin/env bash
# LEDs follow the monitors: `off` when they enter standby, `on` when they wake.
# Only colours change; keyboard and mouse stay powered and can wake the desktop.
set -u
SCRIPTS="${RGB_SCRIPTS:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)}"
OPENRGB="${OPENRGB:-/usr/bin/openrgb}"
RUNTIME="${XDG_RUNTIME_DIR:-/tmp}"
STATE_FILE="$RUNTIME/rgb-naranja.state" # written by rgb-toggle.sh
MARK="$RUNTIME/rgb-naranja.standby"     # present while standby keeps the LEDs dark
MOUSE="Razer Naga Pro V2 (Wireless)"

case "${1:-}" in
off)
    # Switched off by hand: nothing to do now, and nothing to restore later.
    [ "$(cat "$STATE_FILE" 2>/dev/null)" = "off" ] && exit 0
    : > "$MARK"
    timeout 60 "$SCRIPTS/rgb-off.sh"
    echo "LEDs off"
    ;;
on)
    [ -e "$MARK" ] || exit 0
    timeout 60 "$SCRIPTS/apply-naranja.sh"
    # The mouse shows the colour of its active profile, last logged by its own service.
    color="$(journalctl --user -u naga-profile-monitor -o cat -n 500 --no-pager 2>/dev/null |
        sed -n 's/.*applying #\([0-9A-Fa-f]\{6\}\).*/\1/p' | tail -n 1)"
    if [ -n "$color" ]; then
        timeout 10 "$OPENRGB" --noautoconnect -d "$MOUSE" --brightness 30 -m static -c "$color" >/dev/null 2>&1
    fi
    rm -f "$MARK"
    echo "LEDs on"
    ;;
*)
    echo "usage: rgb-standby.sh off|on" >&2
    exit 2
    ;;
esac
