#!/bin/sh
# Disable Oasis autostart for future boots; does not interrupt current session.
APP=/mnt/us/kindle-oasis
rm -f "$APP/config/autostart.enabled"
mkdir -p "$APP/reports"
echo "autostart disabled $(date -u 2>&1)" >> "$APP/reports/autostart.log"
