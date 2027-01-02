# Docker

Runs SuperBot with Claude Code, Codex, and Pi in one container, with [Bot screens](computer.md).

## Start

```sh
cp .env.example .env           # set AUTH_PASSWORD, VAULT_KEY, USER_NAME, and TZ
docker compose up -d --build
```

The first build takes several minutes. Then open `http://127.0.0.1:3000` and log in with your `AUTH_PASSWORD`. For your phone, see [phone.md](phone.md).

Each open Bot screen needs about 1 GB of memory. For a smaller image without screens, set `SUPERBOT_IMAGE=chat` in `.env`.

## Log in to an agent

You only need one. Set `DEFAULT_HARNESS` in `.env` to the one you use before the first start.

```sh
docker compose exec superbot claude auth login
docker compose exec superbot codex login --device-auth
docker compose exec -it superbot pi      # then type /login
```

Or put an API key in `.env`, e.g. `ANTHROPIC_API_KEY`, `CODEX_API_KEY`, or `OPENROUTER_API_KEY` (Pi), and run `docker compose up -d` again.

## Your data

Four volumes survive restarts and rebuilds. `docker compose down -v` deletes them.

- `data`: database, Bot memory, and the Bots' browser sign-ins.
- `workspace`: the Bots' files.
- `home`: agent logins and sessions. Treat it like a password.
- `backups`: one backup a day. It's on the same disk, so also keep one elsewhere: [backup.md](backup.md).

`HOST`, `DATA_DIR`, and `WORKSPACE_DIR` from `.env` are ignored in Docker. `PORT` is the port on your machine.

## Good to know

- **Remote access:** the port is open only on the host itself. Put an HTTPS proxy (e.g. Caddy) on the host in front of it. Don't buffer `/api/events`.
- **Permissions:** Bots run as a normal user and ask before risky actions ([limits](approvals.md#limits)). They can reach the internet and everything in the three volumes, but not the host's files. Don't mount the Docker socket or your home folder.
- **Browser sandbox:** Chromium keeps its own sandbox, which needs two system calls that Docker blocks by default. `deploy/docker/seccomp.json` is Docker's standard list plus those two. Some hosts, Ubuntu 24.04 among them, can also block it through AppArmor. Then a Bot's browser says "This server blocks the browser's sandbox". Either allow it on the host with `sudo sysctl kernel.apparmor_restrict_unprivileged_userns=0`, or set `BROWSER_SANDBOX=off` in `.env`, which makes a malicious website more dangerous to your Bots' files.
- **More tools:** Bots can't install system packages. Add them to the `apt-get` line in the `Dockerfile` and rebuild.
- **Update agents:** change the versions in the `Dockerfile` and run `docker compose up -d --build`.

## More people

Give each person their own SuperBot. Chats, files, sign-ins, and Vaults stay separate. Copy `.env.example` to `.env.<name>` and set:

```
AUTH_PASSWORD=<their own password>
VAULT_KEY=<a new key>
USER_NAME=<their name>
PORT=3001
ENV_FILE=.env.<name>
```

If you set `BACKUP_FOLDER`, give each person a different folder.

Then start it, and log in to an agent for them:

```sh
docker compose -p <name> --env-file .env.<name> up -d
docker compose -p <name> --env-file .env.<name> exec superbot claude auth login
```

With Tailscale, give it its own address: `tailscale serve --bg --https=8443 3001`.
