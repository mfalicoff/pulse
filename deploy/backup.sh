#!/bin/sh
# Pulse's backups, run inside the pulse-backup service of compose.yaml (pulse-api's image, which carries sqlite3).
#
#   backup.sh nightly          every day at PULSE_BACKUP_AT (HH:MM, UTC): one backup, then keep the last PULSE_BACKUP_KEEP
#   backup.sh once             one backup now
#   backup.sh restore <file>   replace /data with a backup (pulse-api stopped first: restore.sh does it all)
#
# A backup is one archive, /backups/pulse-<UTC time>.tar.gz, holding pulse.db (a VACUUM INTO copy, checked with
# PRAGMA integrity_check) and files/ (the raw files folder). The database is copied before the files, so every file the
# copy refers to is in the archive.
#
# Output names what ran and whether it worked: never a value from the database.
set -eu

DATA=/data
BACKUPS=/backups
AT=${PULSE_BACKUP_AT:-03:30}
KEEP=${PULSE_BACKUP_KEEP:-14}

say() { printf '%s pulse-backup: %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*"; }
fail() { say "error: $*" >&2; exit 1; }

# One SQLite command on $1, waiting up to 30 s for a writer to finish.
sql() { sqlite3 -batch -bail -cmd '.timeout 30000' "$1" "$2"; }

backup_once() {
	[ -f "$DATA/pulse.db" ] || fail "no database at $DATA/pulse.db"
	[ -d "$BACKUPS" ] && [ -w "$BACKUPS" ] || fail "$BACKUPS is missing or not writable by uid $(id -u)"

	stamp=$(date -u +%Y%m%dT%H%M%SZ)
	work="$BACKUPS/.pulse-$stamp.tmp"
	rm -rf "$work"
	mkdir -p "$work/files"
	trap 'rm -rf "$work"' EXIT

	# A consistent copy of the database while pulse-api keeps running: VACUUM INTO reads it in one transaction.
	sql "$DATA/pulse.db" "VACUUM INTO '$work/pulse.db'"
	[ "$(sql "$work/pulse.db" 'PRAGMA integrity_check')" = ok ] || fail "the copy of the database failed its integrity check"

	if [ -d "$DATA/files" ]; then
		cp -a "$DATA/files/." "$work/files/"
	fi

	tar -C "$work" -czf "$work/archive.tar.gz" pulse.db files
	mv "$work/archive.tar.gz" "$BACKUPS/pulse-$stamp.tar.gz"
	rm -rf "$work"
	trap - EXIT
	say "backup written: pulse-$stamp.tar.gz ($(du -h "$BACKUPS/pulse-$stamp.tar.gz" | cut -f1))"
}

# Keeps the newest $KEEP archives. The names sort by time, and so does the glob.
prune() {
	case "$KEEP" in '' | *[!0-9]* | 0) fail "PULSE_BACKUP_KEEP must be a whole number above 0" ;; esac
	set -- "$BACKUPS"/pulse-[0-9]*T[0-9]*Z.tar.gz
	[ -e "$1" ] || return 0
	drop=$(($# - KEEP))
	for archive; do
		[ "$drop" -gt 0 ] || break
		rm -f "$archive"
		say "old backup removed: $(basename "$archive")"
		drop=$((drop - 1))
	done
}

# Seconds until the next $AT, UTC.
seconds_until_next() {
	case "$AT" in [01][0-9]:[0-5][0-9] | 2[0-3]:[0-5][0-9]) ;; *) fail "PULSE_BACKUP_AT must be HH:MM (UTC)" ;; esac
	now=$(date -u +%s)
	next=$(date -u -d "today $AT" +%s)
	[ "$next" -gt "$now" ] || next=$(date -u -d "tomorrow $AT" +%s)
	echo $((next - now))
}

nightly() {
	seconds_until_next >/dev/null
	say "nightly backups at $AT UTC to $BACKUPS, keeping $KEEP"
	while :; do
		sleep "$(seconds_until_next)"
		# A failed night is logged and retried the next night; the service keeps running.
		if (backup_once); then prune; else say "error: tonight's backup failed" >&2; fi
	done
}

restore() {
	archive=${1:-}
	[ -n "$archive" ] && [ -f "$archive" ] || fail "no backup archive at '$archive'"
	tar -tzf "$archive" pulse.db >/dev/null 2>&1 || fail "$archive is not a Pulse backup (no pulse.db inside)"

	stamp=$(date -u +%Y%m%dT%H%M%SZ)
	incoming="$DATA/.restore-$stamp"
	mkdir -p "$incoming"
	tar -C "$incoming" -xzf "$archive"
	mkdir -p "$incoming/files"
	[ "$(sql "$incoming/pulse.db" 'PRAGMA integrity_check')" = ok ] || {
		rm -rf "$incoming"
		fail "the backup's database failed its integrity check; nothing was changed"
	}

	# What was there before is kept aside, on the same volume, until the operator deletes it.
	aside="$DATA/pre-restore-$stamp"
	mkdir -p "$aside"
	for name in pulse.db pulse.db-journal pulse.db-wal pulse.db-shm files; do
		if [ -e "$DATA/$name" ]; then mv "$DATA/$name" "$aside/"; fi
	done
	mv "$incoming/pulse.db" "$DATA/pulse.db"
	mv "$incoming/files" "$DATA/files"
	rm -rf "$incoming"
	say "restored $(basename "$archive"); the previous data is in $aside"
}

case "${1:-}" in
nightly) nightly ;;
once) backup_once && prune ;;
restore) restore "${2:-}" ;;
*)
	echo "usage: backup.sh nightly | once | restore <archive>" >&2
	exit 2
	;;
esac
