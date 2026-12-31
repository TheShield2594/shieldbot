# syntax=docker/dockerfile:1
# SuperBot: botd plus the harness CLIs. No Bot screens yet. See docs/docker.md.

FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY server server
# The web app is embedded in the binary.
COPY web web
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --release --locked && mkdir /out && cp target/release/botd target/release/botctl /out/

FROM node:24-trixie-slim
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
RUN useradd --create-home --shell /bin/bash bot && install -d -o bot -g bot /data /workspace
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
