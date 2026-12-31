#!/bin/sh
# Manual stop script for kindle-send on Oasis. Only touches our pid file and our temporary firewall rule.
APP=/mnt/us/kindle-oasis/launcher
PIDFILE=$APP/kindle-send.pid
if [ -f "$PIDFILE" ]; then
  PID=$(cat "$PIDFILE" 2>/dev/null)
  if [ -n "$PID" ] && kill -0 "$PID" 2>/dev/null; then
    kill "$PID" 2>/dev/null
    sleep 1
  fi
  rm -f "$PIDFILE"
fi
IPT=/usr/sbin/iptables
if [ -x "$IPT" ]; then
  for N in 1 2 3 4 5 6 7 8; do
    "$IPT" -D INPUT -i wlan0 -p tcp -m tcp --dport 8765 -m state --state NEW -j ACCEPT 2>/dev/null || break
  done
fi
printf 'kindle-send stopped\n' > "$APP/status.txt"
