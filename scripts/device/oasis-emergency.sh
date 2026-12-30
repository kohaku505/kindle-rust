#!/bin/sh
# /mnt/us/emergency.sh
# KMC /etc/upstart/kmc.conf calls this on framework_ready when present.
# Always let the user-partition runner inspect skip-next-boot first; the runner
# is a no-op unless autostart.enabled exists after the one-shot skip check.
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
APP=/mnt/us/kindle-oasis
REPAIR_FLAG=$APP/config/root-repair.request
REPAIR=$APP/bin/root-repair-once.sh
if [ -f "$REPAIR_FLAG" ] && [ -f "$REPAIR" ]; then
	mkdir -p "$APP/reports" "$APP/config"
	/usr/bin/setsid /bin/sh "$REPAIR" >> "$APP/reports/root-repair.log" 2>&1 < /dev/null &
fi
RUNNER=$APP/bin/autostart-runner.sh
[ -f "$RUNNER" ] || exit 0
mkdir -p "$APP/reports"
if [ -x /usr/bin/setsid ]; then
	/usr/bin/setsid /bin/sh "$RUNNER" >> "$APP/reports/autostart.log" 2>&1 < /dev/null &
else
	/usr/bin/nohup /bin/sh "$RUNNER" >> "$APP/reports/autostart.log" 2>&1 < /dev/null &
fi
exit 0
