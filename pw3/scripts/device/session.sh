#!/bin/sh
# Long-lived user-partition session: pauses the stock WM while cycling the Rust
# launcher <-> pure-Rust reader. KOReader was removed; Java home app stays alive
# so the stock USBMS handoff does not require thawing the full UI stack.
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
APP=/mnt/us/kindle-rust
LOG=$APP/log/session.log
PIDFILE=$APP/session.pid
mkdir -p "$APP/log"
if [ -f "$PIDFILE" ]; then
  OLD=$(cat "$PIDFILE" 2>/dev/null)
  if [ -n "$OLD" ] && kill -0 "$OLD" 2>/dev/null; then
    echo "exclusive session already running pid=$OLD"
    exit 0
  fi
fi
echo $$ > "$PIDFILE"
UI_RESTORED="0"
REBOOTING="0"
restore_stock() {
  if [ "$UI_RESTORED" = "1" ]; then
    return
  fi
  UI_RESTORED="1"
  if [ "$REBOOTING" = "1" ]; then
    echo "restore skipped: rebooting cleanly to stock" >> "$LOG"
    return
  fi
  echo "restore begin uptime=$(cut -d' ' -f1 /proc/uptime 2>/dev/null)" >> "$LOG"
  lipc-set-prop com.lab126.pillow disableEnablePillow enable 2>/dev/null
  killall -CONT awesome 2>/dev/null
  killall -CONT volumd 2>/dev/null
  echo "restore after_CONT uptime=$(cut -d' ' -f1 /proc/uptime 2>/dev/null)" >> "$LOG"
  usleep 800000 2>/dev/null || sleep 1
  echo "restore after_settle uptime=$(cut -d' ' -f1 /proc/uptime 2>/dev/null)" >> "$LOG"
  HOME_PIDS=$(pidof KPPMainAppV2 2>/dev/null; pidof KPPMainApp 2>/dev/null)
  if [ -n "$HOME_PIDS" ]; then
    echo "restore existing stock home alive pids=$HOME_PIDS; skip appmgrd start" >> "$LOG"
  else
    lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home 2>/dev/null
    echo "restore started stock home uptime=$(cut -d' ' -f1 /proc/uptime 2>/dev/null)" >> "$LOG"
  fi
  rm -f "$PIDFILE"
  echo "=== session restored stock ui $(date) uptime=$(cut -d' ' -f1 /proc/uptime 2>/dev/null) ===" >> "$LOG"
  sync
}
trap restore_stock 0 1 2 15

# On-demand USB mass storage handoff from the Rust shelf.
#
# The exporter (stock volumd + awesome/Pillow) lives on the same user
# partition as our binaries, so the Rust launcher exits first (rc=46). We
# resume the stock display/USB components well enough for the normal Kindle
# USBMS screen and host mount to work, wait for the USB mode to end (safe
# eject + unplug), then pause them again and relaunch the Rust shelf in the
# same boot. No system partition or bootloader state is touched.
drive_mode_state() {
  lipc-get-prop com.lab126.volumd driveModeState 2>/dev/null | tr -d ' \r\n'
}

usbms_handoff() {
  echo "usbms: handoff begin $(date) uptime=$(cut -d' ' -f1 /proc/uptime 2>/dev/null)" >> "$LOG"
  UI_RESTORED="0"
  lipc-set-prop com.lab126.pillow disableEnablePillow enable 2>/dev/null
  killall -CONT awesome 2>/dev/null
  killall -CONT volumd 2>/dev/null
  sleep 1
  HOME_PIDS=$(pidof KPPMainAppV2 2>/dev/null; pidof KPPMainApp 2>/dev/null)
  if [ -z "$HOME_PIDS" ]; then
    lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home 2>/dev/null
    echo "usbms: stock home started" >> "$LOG"
  else
    echo "usbms: stock home already alive pids=$HOME_PIDS" >> "$LOG"
  fi
  sync

  # Wait up to 45 seconds for volumd to enter drive mode. If the cable was
  # not connected to a data host, return to the Rust shelf cleanly.
  SEEN="0"
  N="0"
  while [ "$N" -lt "90" ]; do
    STATE=$(drive_mode_state)
    if [ -n "$STATE" ] && [ "$STATE" != "0" ]; then
      SEEN="1"
      echo "usbms: drive mode active state=$STATE after ${N} polls $(date)" >> "$LOG"
      break
    fi
    N=$((N + 1))
    usleep 500000 2>/dev/null || sleep 1
  done

  if [ "$SEEN" = "1" ]; then
    # Stay in stock USB mode until eject/unplug makes driveModeState return 0.
    while true; do
      STATE=$(drive_mode_state)
      if [ -z "$STATE" ] || [ "$STATE" = "0" ]; then
        echo "usbms: drive mode ended state=${STATE:-empty} $(date)" >> "$LOG"
        break
      fi
      sleep 1
    done
  else
    echo "usbms: drive mode not entered within 45s (cable absent or not a data host); returning to Rust shelf" >> "$LOG"
  fi

  # A short settle delay lets volumd finish unwinding the export before the
  # stock display stack is paused again.
  sleep 1
  lipc-set-prop com.lab126.pillow disableEnablePillow disable 2>/dev/null
  killall -STOP awesome 2>/dev/null
  killall -STOP volumd 2>/dev/null
  sync
  echo "usbms: handoff end, stock UI paused again $(date)" >> "$LOG"
}

echo "=== exclusive session start $(date) pid=$$ ===" >> "$LOG"
lipc-set-prop com.lab126.pillow disableEnablePillow disable 2>/dev/null
killall -STOP awesome 2>/dev/null
killall -STOP volumd 2>/dev/null
usleep 300000 2>/dev/null || sleep 1
while true; do
  echo "--- launching rust launcher $(date) ---" >> "$LOG"
  KINDLE_RUST_SESSION=1 "$APP/bin/kindle-launcher" >> "$LOG" 2>&1
  RC=$?
  if [ "$RC" = "46" ]; then
    echo "=== launcher exited rc=46, USBMS handoff $(date) ===" >> "$LOG"
    usbms_handoff
    echo "--- relaunching rust launcher after USBMS $(date) ---" >> "$LOG"
    continue
  fi
  if [ "$RC" = "44" ]; then
    echo "=== launcher exited rc=44, clean reboot to Rust shelf $(date) ===" >> "$LOG"
    rm -f "$APP/config/autostart.skip_next" "$PIDFILE"
    REBOOTING="1"
    sync
    reboot
    sleep 5
    exit 0
  fi
  if [ "$RC" != "42" ]; then
    echo "=== launcher exited rc=$RC, clean reboot to stock $(date) ===" >> "$LOG"
    printf 'skip-next-boot\n' > "$APP/config/autostart.skip_next"
    rm -f "$PIDFILE"
    REBOOTING="1"
    sync
    reboot
    sleep 5
    exit 0
  fi
  TARGET=""
  if [ -s "$APP/data/launch-request.txt" ]; then
    TARGET=$(cat "$APP/data/launch-request.txt" 2>/dev/null)
  fi
  if [ -n "$TARGET" ] && [ -f "$TARGET" ]; then
    ENGINE=""
    if [ -s "$APP/data/launch-engine.txt" ]; then
      ENGINE=$(cat "$APP/data/launch-engine.txt" 2>/dev/null)
    fi
    if [ "$ENGINE" = "rust" ]; then
      echo "--- launching pure-rust reader (native WeRead panel) target=$TARGET $(date) ---" >> "$LOG"
    else
      echo "--- launching pure-rust reader target=$TARGET $(date) ---" >> "$LOG"
    fi
    "$APP/bin/kindle-reader" "$TARGET" >> "$LOG" 2>&1
    KRC=$?
    echo "=== rust reader exited rc=$KRC $(date) ===" >> "$LOG"
    rm -f "$APP/data/launch-engine.txt"
  else
    echo "--- launcher requested no readable book target; returning to Rust shelf $(date) ---" >> "$LOG"
    KRC=0
  fi
  usleep 200000 2>/dev/null || sleep 1
done
if [ "$REBOOTING" = "1" ]; then
  exit 0
fi
restore_stock
exit 0
