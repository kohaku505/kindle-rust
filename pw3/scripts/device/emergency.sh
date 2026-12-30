#!/bin/sh
# /mnt/us/emergency.sh
# Existing KMC kmc.conf runs this file on framework_ready when present.
# Strict guard: only schedule our launcher when autostart.enabled exists.
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
APP=/mnt/us/kindle-rust
CFG=$APP/config/autostart.enabled
RUNNER=$APP/scripts/autostart-runner.sh
[ -f "$CFG" ] || exit 0
[ -f "$RUNNER" ] || exit 0
mkdir -p "$APP/log"
if [ -x /usr/bin/setsid ]; then
  /usr/bin/setsid /bin/sh "$RUNNER" >> "$APP/log/autostart.log" 2>&1 < /dev/null &
else
  /bin/sh "$RUNNER" >> "$APP/log/autostart.log" 2>&1 < /dev/null &
fi
exit 0
