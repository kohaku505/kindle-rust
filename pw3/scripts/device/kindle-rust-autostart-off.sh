#!/bin/sh
# Disable autostart. The running session is not interrupted.
APP=/mnt/us/kindle-rust
rm -f "$APP/config/autostart.enabled"
mkdir -p "$APP/log"
echo "autostart disabled $(date)" >> "$APP/log/autostart.log"
printf 'kindle-rust autostart disabled\n' > "$APP/status.txt"
