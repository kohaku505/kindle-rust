#!/bin/sh
# Oasis user-partition Rust session manager (launcher <-> reader + USBMS handoff).
#
# Derived from the PW3 session.sh pattern. The stock display stack is paused
# only while Rust UI owns the panel. On rc=46 it is resumed, stock volumd runs
# the normal USB drive mode, then Rust is relaunched after the cable is removed.
#
# Bring-up test environment (optional):
#   OASIS_TEST_LAUNCHER_IDLE_SECS=90   launcher auto-exit per run
#   OASIS_TEST_READER_IDLE_SECS=180    reader watchdog
# Production/autostart should leave both unset.
BASE=/mnt/us/kindle-oasis
APP="$BASE/launcher"
LAUNCHER="$BASE/bin/oasis-launcher"
READER="$BASE/bin/oasis-reader"
REQUEST="$APP/data/launch-request.txt"
LOG="$BASE/reports/oasis-session.log"
mkdir -p "$BASE/reports" "$APP/config" "$APP/data" || exit 1
PIDFILE="$BASE/config/session.pid"
SKIP_FILE="$BASE/config/skip-next-boot"
AUTO_MODE="${OASIS_AUTOSTART:-0}"
exec > "$LOG" 2>&1
echo "=== OASIS SESSION BEGIN $(date -u 2>&1) ==="
echo "id=$(id 2>&1)"
ls -l "$LAUNCHER" "$READER" 2>&1
echo "test_launcher_idle_s=${OASIS_TEST_LAUNCHER_IDLE_SECS:-unset} test_reader_idle_s=${OASIS_TEST_READER_IDLE_SECS:-unset}"
if [ -f "$PIDFILE" ]; then
	OLD_PID=$(cat "$PIDFILE" 2>/dev/null)
	if [ -n "$OLD_PID" ] && kill -0 "$OLD_PID" 2>/dev/null; then
		echo "session already running pid=$OLD_PID; exiting duplicate"
		exit 0
	fi
fi
echo $$ > "$PIDFILE"
echo "autostart_mode=$AUTO_MODE pid=$$"

POWER_TRACE_PID=""
stop_power_trace() {
	if [ -n "$POWER_TRACE_PID" ]; then
		kill "$POWER_TRACE_PID" 2>/dev/null
		POWER_TRACE_PID=""
	fi
}
if [ "$OASIS_POWER_TRACE" = "1" ]; then
	TRACE="$BASE/reports/powerd-trace.log"
	echo "# oasis powerd trace begin $(date -u 2>&1)" > "$TRACE"
	(
		while true; do
			TS=$(date -u '+%Y-%m-%dT%H:%M:%SZ')
			PSTATE=$(lipc-get-prop com.lab126.powerd state 2>/dev/null | tr -d '\r\n')
			PFL=$(lipc-get-prop com.lab126.powerd flIntensity 2>/dev/null | tr -d '\r\n')
			PFRAW=$(lipc-get-prop com.lab126.powerd flRawIntensity 2>/dev/null | tr -d '\r\n')
			PUSB=$(lipc-get-prop com.lab126.powerd isCharging 2>/dev/null | tr -d '\r\n')
			PBATT=$(lipc-get-prop com.lab126.powerd battStateInfo 2>/dev/null | tr -d '\r\n')
			PBACK=$(cat /sys/class/backlight/max77696-bl/brightness 2>/dev/null | tr -d '\r\n')
			PACT=$(cat /sys/class/backlight/max77696-bl/actual_brightness 2>/dev/null | tr -d '\r\n')
			printf '%s state=%s fl=%s raw=%s backlight=%s/%s isChargingProp=%s batt=%s\n' "$TS" "$PSTATE" "$PFL" "$PFRAW" "$PBACK" "$PACT" "$PUSB" "$PBATT" >> "$TRACE"
			sync
			sleep 2
		done
	) &
	POWER_TRACE_PID=$!
	echo "power trace enabled pid=$POWER_TRACE_PID file=$TRACE"
fi

UI_PAUSED=0
HOME_PAUSED=0
HOME_PIDS=""
RESTORED=0
home_proc_state() {
	awk '{print $3}' "/proc/$1/stat" 2>/dev/null
}
# KPP-home freeze (2026-12-23): while awesome/volumd are SIGSTOPped, KPPMainAppV2
# otherwise keeps issuing synchronous LIPC gets to com.lab126.winmgr/volumd; four
# 10s timeouts later it aborts (SIGABRT) and writes a ~204MiB core. Freeze the
# stock home BEFORE its LIPC providers, and resume it only after they are back.
pause_home() {
	HOME_PAUSED=0
	HOME_PIDS=$(pidof KPPMainAppV2 2>/dev/null)
	[ -n "$HOME_PIDS" ] || HOME_PIDS=$(pidof KPPMainApp 2>/dev/null)
	if [ -z "$HOME_PIDS" ]; then
		echo "[exclusive] stock home absent; nothing to freeze"
		return 0
	fi
	echo "[exclusive] freezing stock home before display/volume stack: pids=$HOME_PIDS"
	for p in $HOME_PIDS; do
		kill -STOP "$p" 2>&1
		hsrc=$?
		if [ "$hsrc" -eq 0 ]; then
			HOME_PAUSED=1
		fi
		echo "[exclusive] home_stop_rc=$hsrc pid=$p state_now=$(home_proc_state "$p")"
	done
	# Wait briefly until the home really reports stopped (state T) before freezing its LIPC providers.
	stops=0
	while [ "$stops" -lt 20 ]; do
		all_stopped=1
		for p in $HOME_PIDS; do
			st=$(home_proc_state "$p")
			[ "$st" = "T" ] || [ "$st" = "t" ] || all_stopped=0
		done
		[ "$all_stopped" = "1" ] && break
		usleep 20000 2>/dev/null || sleep 1
		stops=$((stops + 1))
	done
	for p in $HOME_PIDS; do
		echo "[exclusive] home_state pid=$p state=$(home_proc_state "$p") source=$(cat "/proc/$p/comm" 2>/dev/null)"
	done
}
resume_home() {
	if [ "$HOME_PAUSED" != "1" ]; then
		echo "[exclusive] stock home was not frozen by this round; no CONT needed"
		return 0
	fi
	echo "[exclusive] resuming stock home after display/volume services: pids=$HOME_PIDS"
	cont_failed=0
	for p in $HOME_PIDS; do
		if [ -d "/proc/$p" ]; then
			kill -CONT "$p" 2>&1
			rc=$?
			if [ "$rc" -ne 0 ]; then
				cont_failed=1
			fi
			usleep 20000 2>/dev/null || sleep 1
			echo "[exclusive] home_cont_rc=$rc pid=$p state_after=$(home_proc_state "$p")"
		else
			echo "[exclusive] frozen home pid=$p no longer exists; init crash recovery now owns it"
		fi
	done
	if [ "$cont_failed" -eq 0 ]; then
		HOME_PAUSED=0
		HOME_PIDS=""
	else
		echo "[exclusive] warning: home CONT failed for at least one pid; will retry on next restore/trap"
	fi
}
restore_stock() {
	if [ "$UI_PAUSED" = "1" ]; then
		UI_PAUSED=0
		RESTORED=1
		echo "[exclusive] restore begin $(date -u 2>&1)"
		lipc-set-prop com.lab126.pillow disableEnablePillow enable
		echo "[exclusive] pillow_enable_rc=$?"
		killall -CONT awesome
		echo "[exclusive] awesome_cont_rc=$?"
		killall -CONT volumd
		echo "[exclusive] volumd_cont_rc=$?"
		if [ "$HOME_PAUSED" = "1" ]; then
			echo "[exclusive] display/volume services resumed; settling before stock home CONT"
			usleep 800000 2>/dev/null || sleep 1
			resume_home
		fi
		usleep 200000 2>/dev/null || sleep 1
		echo "[exclusive] restore end $(date -u 2>&1)"
	elif [ "$HOME_PAUSED" = "1" ]; then
		# Safety net for a trap/partial pause before UI_PAUSED was set.
		echo "[exclusive] restore fallback: resume home only"
		resume_home
	fi
}
pause_stock() {
	RESTORED=0
	echo "[exclusive] pausing stock: home=STOP-first pillow=disable awesome=STOP volumd=STOP"
	pause_home
	lipc-set-prop com.lab126.pillow disableEnablePillow disable
	echo "[exclusive] pillow_disable_rc=$?"
	killall -STOP awesome
	echo "[exclusive] awesome_stop_rc=$?"
	killall -STOP volumd
	echo "[exclusive] volumd_stop_rc=$?"
	UI_PAUSED=1
	usleep 300000 2>/dev/null || sleep 1
}
drive_mode_state() {
	lipc-get-prop com.lab126.volumd driveModeState 2>/dev/null | tr -d ' \r\n'
}
ORIENT_WATCH_PID=""
start_orient_watch() {
	"$LAUNCHER" --orientation-watcher >>"$LOG" 2>&1 &
	ORIENT_WATCH_PID=$!
	echo "usbms: orientation watcher pid=$ORIENT_WATCH_PID"
}
stop_orient_watch() {
	if [ -n "$ORIENT_WATCH_PID" ]; then
		kill "$ORIENT_WATCH_PID" 2>/dev/null
		wait "$ORIENT_WATCH_PID" 2>/dev/null
		ORIENT_WATCH_PID=""
	fi
}
finish_and_restore() {
	restore_stock
	stop_power_trace
	rm -f "$PIDFILE"
	echo "=== OASIS SESSION END $(date -u 2>&1) ==="
	sync
	exit "$1"
}
finish_and_reboot() {
	restore_stock
	stop_power_trace
	rm -f "$PIDFILE"
	echo "=== OASIS SESSION REBOOT $(date -u 2>&1) reason=$1 ==="
	sync
	reboot
	sleep 5
	echo "reboot command returned (system poweroff may already be in progress); exiting $1"
	exit "$1"
}
trap 'stop_orient_watch; restore_stock; stop_power_trace; rm -f "$PIDFILE"' EXIT
trap 'exit 130' INT TERM HUP

pause_stock

usbms_handoff() {
	echo "usbms: handoff begin $(date -u 2>&1)"
	# Resume original display and volume services. KUAL/stock stays alive; in an
	# autostart deployment start stock home if no home process is present.
	restore_stock
	HOME_PIDS=$(pidof KPPMainAppV2 2>/dev/null; pidof KPPMainApp 2>/dev/null)
	if [ -z "$HOME_PIDS" ]; then
		lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home 2>/dev/null
		echo "usbms: stock home started"
	else
		echo "usbms: stock home already alive pids=$HOME_PIDS"
	fi
	sync
	# Keep reading bma_interrupt while stock/USB mode is active. The user can
	# rotate the device in this phase; without this the next launcher would
	# only see the pre-handoff orientation file until another physical turn.
	start_orient_watch

	SEEN=0
	N=0
	# Poll at 4 Hz so both cable insertion and removal are noticed quickly;
	# lipc-get-prop is cheap and this phase only lasts around the transfer.
	while [ "$N" -lt 180 ]; do
		STATE=$(drive_mode_state)
		if [ -n "$STATE" ] && [ "$STATE" != "0" ]; then
			SEEN=1
			echo "usbms: drive mode active state=$STATE after $N polls $(date -u 2>&1)"
			break
		fi
		N=$((N + 1))
		usleep 250000 2>/dev/null || sleep 1
	done
	if [ "$SEEN" = "1" ]; then
		while true; do
			STATE=$(drive_mode_state)
			if [ -z "$STATE" ] || [ "$STATE" = "0" ]; then
				echo "usbms: drive mode ended state=${STATE:-empty} $(date -u 2>&1)"
				break
			fi
			usleep 250000 2>/dev/null || sleep 1
		done
	else
		echo "usbms: drive mode not entered within 45s; returning to Rust shelf"
	fi
	# Flush any metadata still in the page cache after the host unmounts the
	# FAT volume, then give volumd time to finish unwinding the export before
	# pausing stock again. Do this before sync only when export actually ran.
	if [ "$SEEN" = "1" ]; then
		sync
		echo "usbms: post-export sync done $(date -u 2>&1)"
	fi
	# volumd only needs a short settle after driveModeState returns to zero;
	# resume Rust promptly instead of making the user wait a full second.
	usleep 300000 2>/dev/null || sleep 1
	# Keep the watcher alive across pause_stock AND launcher startup. There is
	# otherwise a ~2 s blind window between stop_orient_watch and the new
	# launcher opening /dev/input/event2; rotating in that window left the
	# orientation file stale (observed round2 startup file=180 while the device
	# was held in a different pose). The watcher is stopped in the launch loop
	# after the new launcher has been running for 4 s.
	pause_stock
	echo "usbms: handoff end, stock paused again $(date -u 2>&1)"
}

ROUND=0
while true; do
	ROUND=$((ROUND + 1))
	echo "--- launching oasis-launcher round=$ROUND $(date -u 2>&1) ---"
	if [ -n "$ORIENT_WATCH_PID" ]; then
		if [ -n "$OASIS_TEST_LAUNCHER_IDLE_SECS" ]; then
			KINDLE_RUST_SESSION=1 OASIS_LAUNCHER_AUTO_EXIT_SECS="$OASIS_TEST_LAUNCHER_IDLE_SECS" "$LAUNCHER" &
		else
			KINDLE_RUST_SESSION=1 "$LAUNCHER" &
		fi
		LPID=$!
		usleep 4000000 2>/dev/null || sleep 4
		stop_orient_watch
		wait "$LPID"
		rc=$?
	else
		if [ -n "$OASIS_TEST_LAUNCHER_IDLE_SECS" ]; then
			KINDLE_RUST_SESSION=1 OASIS_LAUNCHER_AUTO_EXIT_SECS="$OASIS_TEST_LAUNCHER_IDLE_SECS" "$LAUNCHER"
		else
			KINDLE_RUST_SESSION=1 "$LAUNCHER"
		fi
		rc=$?
	fi
	echo "--- oasis-launcher round=$ROUND exited rc=$rc $(date -u 2>&1) ---"
	if [ "$rc" = "42" ]; then
		TARGET=""
		if [ -s "$REQUEST" ]; then
			TARGET=$(cat "$REQUEST" 2>/dev/null)
		fi
		if [ -n "$TARGET" ] && [ -f "$TARGET" ]; then
			echo "--- launching oasis-reader target=$TARGET $(date -u 2>&1) ---"
			if [ -n "$OASIS_TEST_READER_IDLE_SECS" ]; then
				OASIS_READER_AUTO_EXIT_SECS="$OASIS_TEST_READER_IDLE_SECS" "$READER" "$TARGET"
			else
				"$READER" "$TARGET"
			fi
			krc=$?
			echo "--- oasis-reader exited rc=$krc $(date -u 2>&1) ---"
			usleep 200000 2>/dev/null || sleep 1
			continue
		fi
		echo "--- rc=42 but launch target missing/empty: '$TARGET' ---"
		finish_and_restore "$rc"
	fi
	if [ "$rc" = "46" ]; then
		usbms_handoff
		continue
	fi
	if [ "$rc" = "0" ]; then
		if [ "$AUTO_MODE" = "1" ]; then
			echo "--- rc=0 reboot-to-stock requested in autostart mode; one-shot skip next boot then reboot ---"
			printf 'skip-next-boot\n' > "$SKIP_FILE"
			finish_and_reboot 0
		fi
		echo "--- session ended cleanly via rc=0 (manual mode: restore only, no reboot) ---"
		finish_and_restore 0
	fi
	if [ "$rc" = "44" ]; then
		if [ "$AUTO_MODE" = "1" ] && [ -f "$BASE/config/autostart.enabled" ]; then
			echo "--- rc=44 reboot-to-Rust requested; autostart enabled, rebooting with skip file absent ---"
			rm -f "$SKIP_FILE"
			finish_and_reboot 44
		fi
		echo "--- rc=44 requested in manual mode; restoring stock without reboot ---"
		finish_and_restore 44
	fi
	echo "--- unsupported launcher rc=$rc; ending session and restoring stock ---"
	if [ "$AUTO_MODE" = "1" ]; then
		echo "--- autostart mode: one-shot skip next boot, then reboot to stock after launcher rc=$rc ---"
		printf 'skip-next-boot\n' > "$SKIP_FILE"
		finish_and_reboot "$rc"
	fi
	finish_and_restore "$rc"
done
