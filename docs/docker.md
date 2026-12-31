# Docker

Runs SuperBot with Claude Code, Codex, and Pi in one container. Chat, memory, routines, and Bot to Bot work. Bot screens (browser, live view, handoff) don't yet: use [the VPS setup](backend.md) for those.

## Start

```sh
cp .env.example .env           # set AUTH_PASSWORD, VAULT_KEY, USER_NAME, and TZ
docker compose up -d --build
```

Open `http://127.0.0.1:3000`. Any username, and your `AUTH_PASSWORD`.

## Log in to an agent

You only need one. Set `DEFAULT_HARNESS` in `.env` to the one you use before the first start.

```sh
docker compose exec superbot claude auth login
docker compose exec superbot codex login --device-auth
docker compose exec -it superbot pi      # then type /login
```

Or put an API key in `.env`, e.g. `ANTHROPIC_API_KEY`, `CODEX_API_KEY`, or `OPENROUTER_API_KEY` (Pi), and run `docker compose up -d` again.

## Your data

Three volumes survive restarts and rebuilds. `docker compose down -v` deletes them.

- `data`: database and Bot memory. Back this up.
- `workspace`: the Bots' files.
- `home`: agent logins and sessions. Treat it like a password.

`HOST`, `DATA_DIR`, and `WORKSPACE_DIR` from `.env` are ignored in Docker. `PORT` is the port on your machine.

## Good to know

- **Remote access:** the port is open only on the host itself. Put an HTTPS proxy (e.g. Caddy) on the host in front of it. Don't buffer `/api/events`.
- **Permissions:** Bots run as a normal user and ask before risky actions ([limits](approvals.md#limits)). They can reach the internet and everything in the three volumes, but not the host's files. Don't mount the Docker socket or your home folder.
- **More tools:** Bots can't install system packages. Add them to the `apt-get` line in the `Dockerfile` and rebuild.
- **Update agents:** change the versions in the `Dockerfile` and run `docker compose up -d --build`.
