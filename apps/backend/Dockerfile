# syntax=docker/dockerfile:1
# pulse-api's image, built from apps/backend (the build context). CI builds it for amd64 and arm64
# (.github/workflows/images.yml); deploy/compose.yaml runs it. Each architecture builds natively, with no emulation.
FROM rust:1-slim-trixie AS build

WORKDIR /src
# The query macros read the committed cache in .sqlx (.cargo/config.toml sets SQLX_OFFLINE), so no database is needed.
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin pulse-api \
    && cp target/release/pulse-api /usr/local/bin/pulse-api

FROM debian:trixie-slim

# ca-certificates for the HTTPS calls out (rustls reads the system roots), sqlite3 for the nightly backup's VACUUM INTO
# and the restore's integrity check (deploy/backup.sh, deploy/restore.sh), curl for the health check.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl sqlite3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /data --no-create-home pulse \
    && mkdir -p /data/files \
    && chown -R pulse:pulse /data

COPY --from=build /usr/local/bin/pulse-api /usr/local/bin/pulse-api

# The database and the files folder live on one volume, so a backup and a restore treat them together.
ENV PULSE_BIND=0.0.0.0:8080 \
    PULSE_DATABASE_URL=sqlite:///data/pulse.db?mode=rwc

USER pulse
WORKDIR /data
VOLUME ["/data"]
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["curl", "-fsS", "-o", "/dev/null", "http://127.0.0.1:8080/healthz"]

ENTRYPOINT ["pulse-api"]
