#!/bin/sh
# Manual launcher for user-space kindle-send. No boot hooks, no persistent system writes.
APP=/mnt/us/kindle-rust
BIN=$APP/bin/kindle-send
LOG=$APP/log/kindle-send.log
DIAG=$APP/log/start-diag.txt
PIDFILE=$APP/kindle-send.pid
TOKENFILE=$APP/config/token.txt
mkdir -p "$APP/log" "$APP/data" /mnt/us/documents/inbox
if [ -f "$PIDFILE" ]; then
  OLD=$(cat "$PIDFILE" 2>/dev/null)
  if [ -n "$OLD" ] && kill -0 "$OLD" 2>/dev/null; then
    kill "$OLD" 2>/dev/null
    sleep 1
  fi
fi
TOKEN=$(cat "$TOKENFILE" 2>/dev/null)
if [ -z "$TOKEN" ]; then
  printf 'missing token file\n' > "$APP/status.txt"
  exit 1
fi
if [ ! -x "$BIN" ]; then
  chmod +x "$BIN" 2>/dev/null
fi
printf '' > "$LOG"
cd "$APP" || exit 1
# --detach double-forks and calls setsid inside the Rust binary.
"$BIN" --detach --pid-file "$PIDFILE" --allow-wlan-inbound --bind 0.0.0.0:8765 --dir /mnt/us/documents/inbox --token "$TOKEN" --idle-secs 300 --max-mb 32 >> "$LOG" 2>&1 < /dev/null
RC=$?
sleep 2
NEWPID=$(cat "$PIDFILE" 2>/dev/null)
ALIVE=no
if [ -n "$NEWPID" ] && kill -0 "$NEWPID" 2>/dev/null; then
  ALIVE=yes
fi
HTTP=$(curl --max-time 3 -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8765/ 2>/dev/null)
IP=$(ifconfig wlan0 2>/dev/null | sed -n 's/.*inet addr:\([0-9.]*\).*/\1/p')
if [ -z "$IP" ]; then
  IP=$(ifconfig wlan0 2>/dev/null | sed -n 's/.*inet \([0-9.]*\).*/\1/p')
fi
if [ -z "$IP" ]; then
  IP=KINDLE_IP
fi
{
  printf 'kindle-send start requested\n'
  printf 'launcher_rc=%s\n' "$RC"
  printf 'pid=%s\n' "$NEWPID"
  printf 'alive_after_2s=%s\n' "$ALIVE"
  printf 'local_http=%s\n' "$HTTP"
  printf 'url=http://%s:8765/\n' "$IP"
  printf 'token=%s\n' "$TOKEN"
  printf 'upload_dir=/mnt/us/documents/inbox\n'
  printf 'idle_secs=300 max_mb=32\n'
  printf 'stop=kindle-rust-send-stop\n'
} > "$APP/status.txt"
{
  echo "=== start-diag ==="
  date 2>/dev/null
  echo "alive_after_2s=$ALIVE local_http=$HTTP pid=$NEWPID"
  echo "=== tools ==="
  for c in setsid nohup curl wget netstat iptables lipc-set-prop; do command -v "$c" 2>/dev/null || echo "$c: not in PATH"; done
  echo "=== kindle-send procs ==="
  ps 2>/dev/null | grep '[k]indle-send'
  echo "=== listening tcp ==="
  cat /proc/net/tcp 2>/dev/null | head -n 20
  echo "=== iptables input ==="
  iptables -S INPUT 2>&1 | head -n 40
} > "$DIAG" 2>&1
printf 'kindle-send status: %s\n' "$(cat "$APP/status.txt")"
