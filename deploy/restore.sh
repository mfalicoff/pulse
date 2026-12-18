#!/bin/sh
# Restores Pulse from one backup archive (made by backup.sh), on the host, from this folder:
#
#   ./restore.sh backups/pulse-20261218T033000Z.tar.gz
#
# Stops pulse-api and the backups, replaces the database and the files folder on the pulse-data volume (keeping what was
# there in /data/pre-restore-<time>), starts the stack again, which applies any newer migrations, and waits until
# pulse-api is ready. The restore drill in README.md walks through it.
#
# Set COMPOSE to another compose command (for example "podman compose").
set -eu

cd "$(dirname "$0")"
COMPOSE=${COMPOSE:-docker compose}

archive=${1:-}
if [ -z "$archive" ] || [ ! -f "$archive" ]; then
	echo "usage: ./restore.sh <backup archive>" >&2
	exit 2
fi
dir=$(cd "$(dirname "$archive")" && pwd)
name=$(basename "$archive")

echo "Stopping pulse-api and the backups"
$COMPOSE stop pulse-api pulse-backup

echo "Restoring $name"
$COMPOSE run --rm --no-deps -v "$dir:/restore:ro" pulse-backup restore "/restore/$name"

echo "Starting the stack"
$COMPOSE up -d

echo "Waiting for pulse-api to be ready"
tries=0
until $COMPOSE exec -T pulse-api curl -fsS -o /dev/null http://127.0.0.1:8080/readyz 2>/dev/null; do
	tries=$((tries + 1))
	if [ "$tries" -ge 60 ]; then
		echo "pulse-api is not ready after 2 minutes: check '$COMPOSE logs pulse-api'" >&2
		exit 1
	fi
	sleep 2
done
echo "Restored and ready. Check the app, then delete the old data: see README.md, \"Restore drill\""
