# syntax=docker/dockerfile:1
# pulse-planner's image, built from apps/planner (the build context). CI builds it for amd64 and arm64
# (.github/workflows/images.yml); deploy/compose.yaml runs it. It stores nothing, so it has no volume.
FROM python:3.12-slim-trixie AS build

COPY --from=ghcr.io/astral-sh/uv:0.13.9 /uv /usr/local/bin/uv
ENV UV_COMPILE_BYTECODE=1 UV_LINK_MODE=copy UV_PYTHON_DOWNLOADS=never

WORKDIR /app
# Dependencies first, so a source change doesn't reinstall them.
COPY pyproject.toml uv.lock ./
RUN --mount=type=cache,target=/root/.cache/uv \
    uv sync --locked --no-dev --no-install-project
COPY README.md ./
COPY src ./src
RUN --mount=type=cache,target=/root/.cache/uv \
    uv sync --locked --no-dev --no-editable

FROM python:3.12-slim-trixie

RUN useradd --system --uid 10001 --no-create-home --home-dir /app pulse

COPY --from=build /app/.venv /app/.venv

ENV PATH="/app/.venv/bin:$PATH" \
    PYTHONUNBUFFERED=1 \
    PULSE_PLANNER_HOST=0.0.0.0 \
    PULSE_PLANNER_PORT=8000

USER pulse
WORKDIR /app
EXPOSE 8000

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["python", "-c", "import os, urllib.request; urllib.request.urlopen(f\"http://127.0.0.1:{os.environ['PULSE_PLANNER_PORT']}/healthz\", timeout=4)"]

ENTRYPOINT ["pulse-planner"]
