# Backend

One Rust binary, `botd`. It serves the web app, stores everything in SQLite, and runs each Bot on a coding-agent CLI.

## How it works

- **Bots** live in SQLite. Each Bot has a harness (`claude`, `codex`, or `pi`), an optional model, and a harness session id.
- **A message** is queued. Each Bot runs one task at a time, in order. Different Bots run in parallel.
- **A run** spawns the harness CLI in the shared workspace, streams its JSON events, and saves each text block as a chat bubble.
- **Live updates** go to the browser over one Server-Sent Events stream: new messages, streaming text, and what the Bot is doing ("Running: ls").
- **Memory** is plain files, re-sent in the system prompt every run. The Bot edits them itself:
  - `DATA_DIR/bots/<id>/MEMORY.md`: one Bot's job, rules, and work log.
  - `DATA_DIR/USER.md`: facts about the user, shared by all Bots.
- **The computer** is `WORKSPACE_DIR`, shared by all Bots, like Grok Bot's shared VM.
- **Files** in chat are kept in `DATA_DIR/files/<bot>/<id>/`, read-only. A Bot gets the path, which every harness can open. It sends one back with `botctl send`. Web pages from a Bot open in a sandbox without access to SuperBot.
- **Search** is SQLite full-text search over all messages and file names.
- **Routines** are cron schedules. Bots create them with the `botctl` CLI, which works from any harness's shell.
- **Quiet routines**: a routine that only watches for something can answer `[quiet]`. Then the chat shows nothing. Run it by hand to get an answer anyway.
- **Initiative**: the primary Bot offers work in chat and suggests routines with `botctl routine suggest`, a card with Add and Dismiss. It doesn't repeat what you turned down. It also tells you when an app signs you out, or when Slack or the mailbox has been down for an hour (`watch.rs`).
- **Daily check-in**: an ordinary routine, off until you add it. Click the primary Bot's name, then **Check in with me every day**. Each run uses your AI plan.
- **Bot to Bot**: a Bot runs `botctl ask "<Bot>" "<message>"`. The other Bot answers in its own chat and the reply prints back. If it takes over 9 minutes, the reply arrives later as a new message.
- **Model and effort** are saved per Bot. The web app shows a faint picker above the input. Unset means the harness default.
- **Choice cards**: a reply ending in a ` ```question ` JSON block becomes a multiple-choice card.
- **Restarts**: queued messages run after a restart. A task that was running is reported as interrupted, not re-run, so it can't repeat an action like sending an email.

## Harness adapters

Each adapter is one file in `server/src/adapters/`. It builds the command line and maps the CLI's JSON lines to five events: session, text delta, text, tool, error.

- **Claude Code**: `claude -p --output-format stream-json --resume <id>`. System prompt via `--append-system-prompt`, fresh every run.
- **Codex**: `codex exec --json`, then `codex exec resume <id>`. Instructions via `-c developer_instructions=...`. Codex only reads them when a session starts, so later memory edits reach it through the memory file.
- **Pi**: `pi --mode json --session-dir <bot dir> --session-id <id>`. System prompt via `--append-system-prompt`.

All three run with their own permission prompts off (`--dangerously-skip-permissions` and equivalents). SuperBot checks each tool call instead: see [Approvals](approvals.md).

Add a harness: write one adapter file and add it to `get()` and `NAMES` in `adapters/mod.rs`.

## Run it

```sh
cargo build --release          # makes target/release/botd and target/release/botctl
cp .env.example .env           # fill it in
set -a; . ./.env; set +a
./target/release/botd
```

Settings are in [.env.example](../.env.example). Keep `botctl` next to `botd`: the server puts that folder on the Bots' PATH.

## Deploying on a Linux VPS

- Keep your server IP, domain, and secrets out of this repo. They go in `.env` on the server.

- Install the harness CLIs you want and log them in **as the user that runs `botd`**: `claude` (then `claude login` or `ANTHROPIC_API_KEY`), `codex` (`codex login` or `OPENAI_API_KEY`), `pi` (provider API key, e.g. `OPENROUTER_API_KEY`). Their env vars pass through to the Bots.
- Run `botd` as a normal user, not root. Claude Code refuses to skip permissions as root.
- Run it under systemd with `Restart=always`. It shuts down cleanly on SIGTERM.
- Put HTTPS in front (e.g. Caddy) and set `AUTH_PASSWORD` and `HOST=0.0.0.0`, or keep `HOST=127.0.0.1` behind the proxy. You log in with that password. Set `X-Forwarded-Proto` in the proxy (Caddy does).
- Proxies must allow uploads of 250 MB. Caddy does. In nginx, set `client_max_body_size 250m`.
- Proxies must not buffer `/api/events` (it's an SSE stream).
- Set `TZ` to the user's time zone. Routines use it.
- Set `BACKUP_DIR` for a daily backup: [backup.md](backup.md).
- `GET /healthz` returns `{"ok":true}` without auth.

## API

All JSON. Browser auth: a cookie from `POST /login`. Scripts: HTTP Basic with any username and `AUTH_PASSWORD`. Each Bot has its own token, which only allows what `botctl` needs.

- `GET /api/state`: user name, installed harnesses, all Bots
- `GET /api/events`: SSE stream (`message`, `messageUpdate`, `messageDeleted`, `draft`, `status`, `bot`, `botDeleted`, `resync`)
- `POST /api/bots` `{name, harness?, model?, color?, shape?}`
- `PATCH /api/bots/:id` `{name?, hidden?, harness?, model?, effort?, approvals?}`, `DELETE /api/bots/:id`
- `GET /api/harnesses/:name/models`: models and reasoning efforts the harness offers (Claude Code: aliases; Codex: `codex debug models`; Pi: `pi --list-models`)
- `GET|POST /api/bots/:id/messages` `{text, files?: [id], answer?: {messageId, option}}`. Reading: `?before=`, `?after=`, or `?around=` a message id
- `POST /api/bots/:id/files?name=`: uploads a file (the body is its content), `GET /api/bots/:id/files/:file`
- `GET /api/search?q=`: finds messages in all chats
- `GET /api/backup`, `GET /api/backup/download`
- `POST /api/bots/:id/read`, `POST /api/bots/:id/stop`
- `GET|POST /api/bots/:id/routines` `{name, cron, instruction}`, or `{name, webhook: true, instruction}`
- `PATCH|DELETE /api/routines/:id` `{enabled?, name?, cron?, instruction?}`
- `GET|POST|DELETE /api/push`, `POST /api/push/test`: notifications on this device
- `GET /api/connections`, `POST|DELETE /api/connections/slack|mail`: Slack and the mailbox
- `GET /api/directory`, `POST /api/directory/:name`: apps SuperBot connects to directly
- `GET|POST|DELETE /api/composio`: the Composio key and connected apps
- `GET /api/composio/apps?q=`, `POST|DELETE /api/composio/apps/:slug`: find, connect, disconnect
- `POST /api/apps/:name/login`: starts an app sign-in, which ends at `/oauth/callback`
- `GET /api/bots/:id/screen`: starts the Bot's screen and returns its live view URL
- `POST /api/routines/:id/run`, `GET /api/routines/:id/hook`: a webhook routine's address and key
- `POST /hooks/:id`: starts a webhook routine (its own key, no login)
- `GET|POST /api/rules` `{kind: ask|allow, pattern}`, `DELETE /api/rules/:id`
- `GET|POST /api/secrets` `{name, value, note?}`, `DELETE /api/secrets/:name`. Values never come back out.
- `GET|POST /api/apps` `{name, url, secret?}`, `DELETE /api/apps/:name`
- `GET /api/skills`, `GET|DELETE /api/skills/:name`
- Bots only: `POST /api/guard`, `/api/share`, `/api/suggest`, `/api/approve`, `/api/ask`, `/api/handoff`, `/api/secrets/run`, and `/mcp/:app`
- `POST /api/handoff` `{text}`: `botctl handoff`; waits for the user's answer

## Not built yet

Teams chat, team accounts, per-Bot resource limits.

Computer use (each Bot's screen, browser, and live view) is in [computer.md](computer.md).
