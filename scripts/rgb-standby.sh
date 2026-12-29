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

switched_off() { [ "$(cat "$STATE_FILE" 2>/dev/null)" = "off" ]; }
fail() {
    echo "$1" >&2
    exit 1
}

case "${1:-}" in
off)
    # Switched off by hand: nothing to do now, and nothing to restore later.
    switched_off && exit 0
    : > "$MARK"
    timeout 60 "$SCRIPTS/rgb-off.sh" || fail "LEDs could not be switched off"
    echo "LEDs off"
    ;;
on)
    [ -e "$MARK" ] || exit 0
    if switched_off; then # by hand, while the standby lasted
        rm -f "$MARK"
        exit 0
    fi
    # On failure the mark stays, so the next `on` tries again.
    timeout 60 "$SCRIPTS/apply-naranja.sh" || fail "LEDs could not be restored"
    # The mouse shows the colour of its active profile, last logged by its own service.
    color="$(journalctl --user -u naga-profile-monitor -o cat -n 500 --no-pager 2>/dev/null |
        sed -n 's/.*applying #\([0-9A-Fa-f]\{6\}\).*/\1/p' | tail -n 1)"
    if [ -n "$color" ]; then
        timeout 10 "$OPENRGB" --noautoconnect -d "$MOUSE" --brightness 30 -m static -c "$color" >/dev/null 2>&1 ||
            echo "mouse colour not restored" >&2
    fi
    rm -f "$MARK"
    echo "LEDs on"
    ;;
*)
    echo "usage: rgb-standby.sh off|on" >&2
    exit 2
    ;;
esac
