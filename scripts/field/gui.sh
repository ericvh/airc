#!/usr/bin/env bash
# Drive airc-gui on a virtual display inside a peer container.
#   gui.sh NAME start | stop | shot FILE | click X Y | type TEXT | key KEYS...
set -euo pipefail
p=$1; c=airc-ft-$p; shift
x() { docker exec "$c" env DISPLAY=:1 "$@"; }
# Without a window manager nothing gives the window keyboard focus.
focus() { docker exec "$c" env DISPLAY=:1 sh -c 'xdotool windowfocus --sync "$(xdotool search --name AiRC | head -1)"'; }
case $1 in
  start)
    docker exec -d "$c" sh -c "pgrep Xvfb >/dev/null || Xvfb :1 -screen 0 1280x800x24 >/tmp/xvfb.log 2>&1"
    sleep 1
    docker exec -d "$c" sh -c "mkdir -p /tmp/xdg && chmod 700 /tmp/xdg && DISPLAY=:1 XDG_RUNTIME_DIR=/tmp/xdg LIBGL_ALWAYS_SOFTWARE=1 airc-gui --state-dir /state >>/tmp/gui.log 2>&1"
    sleep 6 ;;
  stop) docker exec "$c" sh -c "pkill -x airc-gui; sleep 1" || true ;;
  shot) x import -window root /tmp/shot.png; docker cp "$c:/tmp/shot.png" "$2" >/dev/null ;;
  click) focus; x xdotool mousemove "$2" "$3" click 1; sleep 1 ;;
  type) focus; x xdotool type --delay 30 "$2"; sleep 1 ;;
  key) shift; focus; x xdotool key "$@"; sleep 1 ;;
esac
