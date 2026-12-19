#!/bin/sh
# The restore drill, automated: starts a throwaway copy of the stack, writes a marker row and a marker file, backs up,
# changes both, restores the backup with restore.sh and checks both are back, and that the server key is loaded but
# never in the archive. Then removes the copy and its volume.
#
#   ./drill.sh                      # with the images compose.yaml names (PULSE_IMAGE_PREFIX, PULSE_VERSION)
#   COMPOSE="podman compose" ./drill.sh
#
# It runs under its own compose project (pulse-drill) with its own volume and backup folder, so it never touches a
# running Pulse. CI runs it on every change to the images (.github/workflows/images.yml). Its data is invented.
set -eu

cd "$(dirname "$0")"
COMPOSE=${COMPOSE:-docker compose}
export COMPOSE_PROJECT_NAME="${DRILL_PROJECT:-pulse-drill}"
# A random loopback port: the drill talks to pulse-api through compose exec only.
export PULSE_PUBLISH=127.0.0.1:0
PULSE_BACKUP_DIR=$(mktemp -d)
export PULSE_BACKUP_DIR
# The backup service runs as uid 10001.
chmod 777 "$PULSE_BACKUP_DIR"
# A throwaway server key, made for the drill and removed with it, readable by pulse-api's uid 10001.
PULSE_SECRETS_DIR=$(mktemp -d)
export PULSE_SECRETS_DIR
chmod 755 "$PULSE_SECRETS_DIR"
head -c 32 /dev/urandom | base64 >"$PULSE_SECRETS_DIR/secret_key"
chmod 644 "$PULSE_SECRETS_DIR/secret_key"

cleanup() {
	$COMPOSE down --volumes --remove-orphans >/dev/null 2>&1 || true
	rm -rf "$PULSE_BACKUP_DIR" "$PULSE_SECRETS_DIR" 2>/dev/null || true
}
trap cleanup EXIT

api() { $COMPOSE exec -T pulse-api "$@"; }
db() { api sqlite3 -batch -bail -cmd '.timeout 30000' /data/pulse.db "$1"; }
step() { printf '\n== %s\n' "$*"; }
fail() {
	echo "drill failed: $*" >&2
	$COMPOSE logs --no-color --tail 50 >&2 || true
	exit 1
}

wait_ready() {
	tries=0
	until api curl -fsS -o /dev/null http://127.0.0.1:8080/readyz 2>/dev/null; do
		tries=$((tries + 1))
		[ "$tries" -lt 60 ] || fail "pulse-api not ready after 2 minutes"
		sleep 2
	done
}

step "Starting the stack ($COMPOSE_PROJECT_NAME)"
$COMPOSE up -d --no-build
wait_ready
$COMPOSE logs --no-color pulse-api | grep -q '"server key loaded"' || fail "pulse-api did not load the server key"

step "Writing the markers"
db "INSERT INTO server_settings (key, value, updated_at) VALUES ('drill', 'before', 0)"
api sh -c 'echo before > /data/files/drill.txt'

step "Backing up"
$COMPOSE exec -T pulse-backup sh /usr/local/bin/pulse-backup once
archive=
for found in "$PULSE_BACKUP_DIR"/pulse-*.tar.gz; do
	[ -e "$found" ] && archive=$(basename "$found")
done
[ -n "$archive" ] || fail "no backup archive in the backup folder"
! tar -tzf "$PULSE_BACKUP_DIR/$archive" | grep -q secret_key || fail "the backup archive holds the server key"

step "Changing the data after the backup"
db "UPDATE server_settings SET value = 'after' WHERE key = 'drill'"
api sh -c 'echo after > /data/files/drill.txt'

step "Restoring $archive"
COMPOSE="$COMPOSE" ./restore.sh "$PULSE_BACKUP_DIR/$archive"

step "Checking the restored data"
[ "$(db "SELECT value FROM server_settings WHERE key = 'drill'")" = before ] || fail "the database was not restored"
[ "$(api cat /data/files/drill.txt)" = before ] || fail "the files folder was not restored"
api sh -c 'ls -d /data/pre-restore-*' >/dev/null || fail "the previous data was not kept aside"

step "Drill passed"
