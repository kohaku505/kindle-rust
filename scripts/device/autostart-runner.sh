#!/bin/sh
# Detached by /mnt/us/emergency.sh from KMC on framework_ready.
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
APP=/mnt/us/kindle-oasis
CFG=$APP/config/autostart.enabled
SKIP=$APP/config/skip-next-boot
PIDFILE=$APP/config/session.pid
mkdir -p "$APP/reports" "$APP/config"
echo "=== OASIS AUTOSTART scheduled $(date -u 2>&1) pid=$$ ==="
if [ -f "$SKIP" ]; then
	rm -f "$SKIP"
	echo "skip-next-boot consumed; staying in stock UI for this boot"
	exit 0
fi
if [ ! -f "$CFG" ]; then
	echo "autostart disabled; staying in stock UI"
	exit 0
fi
# Let framework_ready finish bringing up stock services before pausing them.
sleep 2
if [ -f "$SKIP" ]; then
	rm -f "$SKIP"
	echo "skip-next-boot appeared during settle wait; staying in stock UI"
	exit 0
fi
if [ ! -f "$CFG" ]; then
	echo "autostart disabled during settle wait"
	exit 0
fi
if [ -f "$PIDFILE" ]; then
	OLD=$(cat "$PIDFILE" 2>/dev/null)
	if [ -n "$OLD" ] && kill -0 "$OLD" 2>/dev/null; then
		echo "session already running pid=$OLD; skipping autostart"
		exit 0
	fi
fi
echo "starting Oasis autostart session $(date -u 2>&1)"
OASIS_AUTOSTART=1 /bin/sh "$APP/bin/oasis-session"
rc=$?
echo "Oasis autostart session returned rc=$rc $(date -u 2>&1)"
exit "$rc"
