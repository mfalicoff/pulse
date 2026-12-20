# Deploying Pulse

One server runs Pulse for several people: a Compose stack of `pulse-api`, `pulse-planner` and the nightly backups, with the database and the raw files on one volume. Caddy and Tailscale are yours, in front: the phones reach Pulse over the tailnet only ([architecture.md, Deployment](../docs/pulse/architecture.md#deployment)).

| File | What |
| --- | --- |
| `compose.yaml` | The stack: `pulse-api`, `pulse-planner`, `pulse-backup` and the `pulse-data` volume |
| `.env.example` | The settings `compose.yaml` reads, all optional. Copy to `.env` |
| `Caddyfile.example` | Caddy in front of `pulse-api`, on the Tailscale interface with the tailnet's certificate |
| `backup.sh` | The backups, run inside `pulse-backup`: nightly, once, or a restore |
| `restore.sh` | Restores one backup archive, from the host |
| `drill.sh` | The restore drill, automated, on a throwaway copy of the stack (CI runs it) |

## The stack

| Service | Image | What |
| --- | --- | --- |
| `pulse-api` | `localhost/pulse/pulse-api` | The API the app talks to. Published on `127.0.0.1:8080` for Caddy. Applies the database migrations at start-up. `/healthz` (process) and `/readyz` (database and planner) |
| `pulse-planner` | `localhost/pulse/pulse-planner` | The planner, reachable only by `pulse-api` on the stack's network. Stores nothing |
| `pulse-backup` | `pulse-api`'s image | The nightly backup into `./backups` |

`pulse-api` also mounts `./secrets` read-only for the server key ([Server key](#server-key)); nothing else reads it.

The volume `pulse-data` holds `/data/pulse.db` (the SQLite database) and `/data/files` (the raw files: FIT files and imports, one folder per user). The images aren't published to a registry yet: you build them from this checkout with `docker compose build` (amd64 or arm64, whichever the machine is; CI builds both in `.github/workflows/images.yml`). They are named `${PULSE_IMAGE_PREFIX}/pulse-api:${PULSE_VERSION}` (default `localhost/pulse/…:local`). Containers run as uid 10001.

## Install

On a Linux machine with Docker (or Podman with `podman compose`) and Tailscale:

```bash
git clone https://github.com/mfalicoff/pulse.git && cd pulse/deploy
cp .env.example .env                      # optional: change what you need
mkdir -p backups && sudo chown 10001 backups
mkdir -p secrets && (umask 077 && openssl rand -base64 32 > secrets/secret_key)   # the server key: back it up now
sudo chown 10001 secrets/secret_key
docker compose build
docker compose up -d
docker compose ps                         # pulse-api and pulse-planner healthy
curl -fsS http://127.0.0.1:8080/readyz
```

### Server key

`pulse-api` encrypts each user's Garmin and intervals.icu keys with the server key ([architecture.md, Multi-user](../docs/pulse/architecture.md#multi-user)): 32 random bytes as base64 in `secrets/secret_key` (`PULSE_SECRETS_DIR`, default `./secrets`), mounted read-only at `/run/pulse-secrets` and named by `PULSE_SECRET_KEY_FILE`. The file must be readable by uid 10001 and by nobody else.

- A malformed key file, or one `pulse-api` can't read, stops it from starting, with a log line naming `PULSE_SECRET_KEY` (never its contents).
- Where a file is awkward, give the key itself in `.env` instead: `PULSE_SECRET_KEY=<the output of openssl rand -base64 32>`, plus an empty `PULSE_SECRET_KEY_FILE=` to turn the file off ([.env.example](.env.example)). Setting both stops `pulse-api` from starting, so there is never a doubt about which key is in use; so does a malformed value. `pulse-api` removes the variable from its own environment once read and never logs it, but the value stays in `.env` and in `docker inspect`, which is why the file is recommended.
- Without a key, `pulse-api` starts and logs `server key not configured`; everything works except storing or using someone's Garmin or intervals.icu key.
- Never replace or lose the key once people have connected their accounts: the stored keys can only be read with the one that wrote them, and each person would have to enter theirs again. Key rotation isn't supported yet.

The key is not in the backups (it lives outside `pulse-data`). Keep a copy somewhere as private as the backups but apart from them, such as a password manager.

Then put Caddy in front: copy `Caddyfile.example` into your Caddyfile, replace the Tailscale name and address, and reload Caddy. Caddy gets the `*.ts.net` certificate from the local `tailscaled`. Keep `pulse-api` on loopback (`PULSE_PUBLISH`): Caddy is the only way in.

`pulse-api` limits sign-up, sign-in and refresh per client address, and locks an account's sign-in for a while after too many wrong passwords (`apps/backend/AGENTS.md`, "Sign-in limits"). It reads the client's address from the `X-Forwarded-For` header Caddy adds, but only on connections from `PULSE_TRUSTED_PROXIES`, which compose sets to loopback and the private ranges: Caddy's connection reaches the container from one of them. If you publish `pulse-api` on an interface other people's devices can reach directly, narrow `PULSE_TRUSTED_PROXIES` to Caddy's address, or anyone there could choose the address they are counted as. Keep Caddy's defaults for `X-Forwarded-For`: it replaces whatever a client sent with the address it saw.

## Upgrade

```bash
git pull && docker compose build && docker compose up -d
```

`pulse-api` applies new migrations when it starts, and stops if one fails, so take a backup first (`docker compose run --rm pulse-backup once`). Migrations only move forward: going back to an older image means restoring the backup taken before the upgrade.

## Backups

`pulse-backup` makes one archive a night at `PULSE_BACKUP_AT` (UTC, default `03:30`) in `PULSE_BACKUP_DIR` (default `./backups`), and keeps the newest `PULSE_BACKUP_KEEP` (default 14). Each archive, `pulse-<UTC time>.tar.gz`, holds:

- `pulse.db`: a copy of the database made with SQLite's `VACUUM INTO` while `pulse-api` keeps running, checked with `PRAGMA integrity_check` before it is kept;
- `files/`: the files folder, copied after the database, so every file the copy refers to is there.

`docker compose logs pulse-backup` shows each night's result. A failed night is logged and tried again the next night. A backup now:

```bash
docker compose run --rm pulse-backup once
```

The archives hold everyone's health data. Copy them off the machine (to another disk or a second machine on the tailnet, for example with `rsync` from a cron job after `PULSE_BACKUP_AT`), and keep those copies as private as the server. The server key that encrypts each user's Garmin and intervals.icu keys (`secrets/secret_key`, [Server key](#server-key)) is never in an archive: back it up separately, since the stored keys can't be read without it.

Backups cover SQLite, Pulse's database today. On Postgres, use `pg_dump` instead.

## Restore drill

Do this when you set up a server, after a change to the deployment, and every few months: a backup you haven't restored is a hope, not a backup.

### Automated, on a spare machine

```bash
./drill.sh                                # or: COMPOSE="podman compose" ./drill.sh
```

It starts a throwaway copy of the stack (project `pulse-drill`, its own volume and backup folder, invented data), backs up, changes the data, restores with `restore.sh`, checks the database and the files came back, and removes the copy. It never touches a running Pulse. CI runs it on every change to the images.

### By hand, on the real server

1. **Pick the archive.** `ls -l backups/`. Restoring from an off-site copy: copy it into `backups/` first.
2. **Restore it.**

   ```bash
   ./restore.sh backups/pulse-20261218T033000Z.tar.gz
   ```

   It stops `pulse-api` and `pulse-backup`, checks the archive's database with `PRAGMA integrity_check` (and stops, changing nothing, if it fails), moves the current database and files aside to `/data/pre-restore-<UTC time>` on the volume, puts the archive's in their place, starts the stack, and waits for `/readyz`. `pulse-api` applies any migration newer than the backup as it starts.
3. **Check it.** `docker compose ps` shows everything healthy; open the app and check the last day you expect is there. Anything written after the backup was taken is not in it.
4. **Clean up.** Once you're satisfied, delete the old data kept aside:

   ```bash
   docker compose exec pulse-api sh -c 'rm -rf /data/pre-restore-*'
   ```

   To undo the restore instead, stop `pulse-api` and move the files in `/data/pre-restore-<UTC time>` back.

### A new machine

The same, on a fresh install: follow [Install](#install), copy the archive into `backups/` and the server key into `secrets/secret_key` (owned by uid 10001, mode 600) before the first `docker compose up`, then run `./restore.sh` with the archive.
