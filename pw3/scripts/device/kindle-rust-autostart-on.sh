#!/bin/sh
# Enable autostart for the next boot. Writes only under /mnt/us.
APP=/mnt/us/kindle-rust
mkdir -p "$APP/config" "$APP/log"
printf 'enabled\n' > "$APP/config/autostart.enabled"
echo "autostart enabled for next boot" >> "$APP/log/autostart.log"
printf 'kindle-rust autostart enabled for next boot\n' > "$APP/status.txt"
