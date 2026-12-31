# syntax=docker/dockerfile:1
# SuperBot: botd, the harness CLIs, and Bot screens (browser, live view). See docs/docker.md.
# `--target chat` builds a smaller image without screens.

FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY server server
# The web app is embedded in the binary.
COPY web web
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --release --locked && mkdir /out && cp target/release/botd target/release/botctl /out/

# voxl streams a screen to the web app. Built from source, a few minutes the first time.
FROM rust:1-slim-trixie AS voxl
RUN apt-get update && apt-get install -y --no-install-recommends clang esbuild g++ libopus-dev libx264-dev libyuv-dev pkg-config
ARG VOXL_VERSION=0.3.5
RUN cargo install -q --locked --version "$VOXL_VERSION" voxl-server --no-default-features --root /out

# agent-browser drives websites, agent-desktop drives other apps.
FROM rust:1-slim-trixie AS tools
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl
ARG AGENT_BROWSER_VERSION=0.43.0
ARG AGENT_DESKTOP_VERSION=1.3.1
ARG TARGETARCH
RUN set -eu; gh=https://github.com/vercel-labs; ab="v$AGENT_BROWSER_VERSION"; ad="v$AGENT_DESKTOP_VERSION"; \
    case "$TARGETARCH" in amd64) a=x64 d=x86_64;; arm64) a=arm64 d=aarch64;; *) echo "Unsupported CPU: $TARGETARCH"; exit 1;; esac; \
    mkdir -p /out/bin /out/share /src; \
    curl -fsSL -o /out/bin/agent-browser "$gh/agent-browser/releases/download/$ab/agent-browser-linux-$a"; \
    curl -fsSL "$gh/agent-desktop/releases/download/$ad/agent-desktop-$ad-$d-unknown-linux-gnu.tar.gz" -o /src/ad.tgz; \
    tar -xzf /src/ad.tgz -C /out/bin agent-desktop agent-desktop-linux-clipboard-owner; \
    curl -fsSL "$gh/agent-browser/archive/refs/tags/$ab.tar.gz" -o /src/ab.tgz; \
    tar -xzf /src/ab.tgz -C /src; mv "/src/agent-browser-$AGENT_BROWSER_VERSION/skill-data" /out/share/agent-browser-skills; \
    chmod 755 /out/bin/*

FROM node:24-trixie-slim AS chat
# procps: botd stops tasks with `kill`. tini: reaps processes that Bots leave behind.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl git jq less openssh-client procps python3 ripgrep tini tzdata \
 && rm -rf /var/lib/apt/lists/*
ARG CLAUDE_VERSION=2.1.358
ARG CODEX_VERSION=0.180.0
ARG PI_VERSION=1.12.0
RUN npm install -g --no-fund --no-audit \
      "@anthropic-ai/claude-code@$CLAUDE_VERSION" \
      "@openai/codex@$CODEX_VERSION" \
      "@earendil-works/pi-coding-agent@$PI_VERSION" \
 && npm cache clean --force
# Not root: Claude Code refuses to skip permissions as root.
RUN useradd --create-home --shell /bin/bash bot && install -d -o bot -g bot /data /workspace /backups
# Keep botctl next to botd.
COPY --from=build /out/ /usr/local/bin/
# Run-only for the bot user: Linux then hides these processes' environment (AUTH_PASSWORD, VAULT_KEY) from it.
RUN chmod 711 /usr/local/bin/botd /usr/bin/tini
USER bot
WORKDIR /workspace
# CLI versions come from the image, so Claude Code must not update itself.
ENV HOST=0.0.0.0 PORT=3000 DATA_DIR=/data WORKSPACE_DIR=/workspace DISABLE_AUTOUPDATER=1
# /home/bot holds the harness logins and sessions.
VOLUME ["/data", "/workspace", "/home/bot"]
EXPOSE 3000
HEALTHCHECK --start-period=10s CMD ["botd", "health"]
# Through sh, so tini is started by the bot user. Started by Docker directly, its environment stays readable.
ENTRYPOINT ["sh", "-c", "exec tini -- botd"]

FROM chat AS full
USER root
# The lib* packages are for voxl.
RUN apt-get update \
 && apt-get install -y --no-install-recommends at-spi2-core chromium dbus fonts-noto-color-emoji fonts-noto-core \
      libopus0 libx264-164 libyuv0 openbox x11-utils xvfb \
 && rm -rf /var/lib/apt/lists/* && install -d -m 1777 /tmp/.X11-unix
COPY --from=voxl /out/bin/voxl /usr/local/bin/
COPY --from=tools /out/bin/ /usr/local/bin/
COPY --from=tools /out/share/ /opt/computer/share/
COPY deploy/docker/chromium-sandboxed /usr/local/bin/
ENV AGENT_BROWSER_EXECUTABLE_PATH=/usr/local/bin/chromium-sandboxed AGENT_BROWSER_SKILLS_DIR=/opt/computer/share/agent-browser-skills
USER bot
