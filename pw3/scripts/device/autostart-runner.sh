#!/bin/sh
# Auto-start runner stored entirely on /mnt/us. Started in a new session by emergency.sh.
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
APP=/mnt/us/kindle-rust
CFG=$APP/config/autostart.enabled
LOG=$APP/log/autostart.log
mkdir -p "$APP/log"
{
  echo "=== autostart scheduled $(date) ==="
  if [ -f "$APP/config/autostart.skip_next" ]; then
    rm -f "$APP/config/autostart.skip_next"
    echo "one-shot skip-next-boot consumed; staying in stock UI"
    exit 0
  fi
  sleep 3
  if [ ! -f "$CFG" ]; then
    echo "autostart disabled during settle wait"
    exit 0
  fi
  if pidof kindle-launcher >/dev/null 2>&1; then
    echo "launcher already running; skipping"
    exit 0
  fi
  if [ -f "$APP/session.pid" ]; then
    OLD=$(cat "$APP/session.pid" 2>/dev/null)
    if [ -n "$OLD" ] && kill -0 "$OLD" 2>/dev/null; then
      echo "exclusive session already running; skipping"
      exit 0
    fi
  fi
  echo "starting exclusive session $(date)"
  /bin/sh "$APP/scripts/session.sh"
  echo "exclusive session returned rc=$? $(date)"
} >> "$LOG" 2>&1
