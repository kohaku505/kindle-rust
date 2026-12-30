#!/bin/sh
# Enable Oasis autostart on next boot. Writes only under /mnt/us.
APP=/mnt/us/kindle-oasis
mkdir -p "$APP/config" "$APP/reports"
printf 'enabled\n' > "$APP/config/autostart.enabled"
echo "autostart enabled $(date -u 2>&1)" >> "$APP/reports/autostart.log"
