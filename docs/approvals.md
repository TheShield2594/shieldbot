# Approvals, Vault, apps, webhooks, skills

Open **Settings** (bottom left of the web app) for rules, the Vault, apps, and skills. They are shared by all Bots.

## Approvals

Before every tool call, the harness asks `botd` (through `botctl guard`). Risky ones show a card: **Allow once**, **Always allow**, or **Deny**. The Bot waits up to 30 minutes, then the action is blocked.

Each Bot has a mode (click its name, then **Settings**):

- **Risky actions** (default): deleting, sending data with `curl`, email, `git push`, publishing packages, `ssh`, `sudo`, cloud and database changes, app tools that don't look read-only, and anything touching SuperBot's data or saved sign-ins.
- **Everything but reading**
- **Never**

Rules use `*` for anything, like `git push*` or `mcp__notion__*`. "Ask first" beats "Always allow". An allow rule covers one command, not a chain: `git status*` doesn't allow `git status; rm x`.

### Emails

An email from a connected app (Gmail, Outlook, Fastmail, and others) shows as an email. Press **Edit** to change the people, subject, or message, then **Send**. The Bot is told what you changed. **Always allow this tool** lets it send without asking, so you lose this step.

Emails a Bot sends from a website can't be edited this way.

### Limits

This is a guard rail, not a sandbox. It reads the command, so it can't see:

- what a script does inside (`python3 cleanup.py`)
- what a click on a website does. Bots are told to run `botctl approve` first, but nothing forces them. Use "Everything but reading" to gate every browser command.
- text a Codex Bot types into a program that is already running

All Bots run as one Linux user, so a Bot set on it could get around the check, for example by editing the database from a script. Give Bots accounts with only the access they need.

Without `AUTH_PASSWORD`, anyone on the machine can answer cards, Bots included. Always set it.

## Vault

Set `VAULT_KEY` to turn it on. Secrets are encrypted in the database. Keep the key: without it they can't be read.

A Bot runs a command with a secret, and never gets the value itself:

```sh
botctl secret run GITHUB_TOKEN -- sh -c 'curl -H "Authorization: Bearer $GITHUB_TOKEN" https://api.github.com/user'
```

You approve each use. The value is replaced with its name in the output. A command that encodes or saves the value could still leak it, so read the card.

Don't leave `.env` readable by the user that runs `botd`, or Bots can read the key. In Docker, `.env` isn't in the container. With systemd, use a root-only `EnvironmentFile`.

## Apps

Pick one from the list, or connect a remote MCP server by address, with a token from the Vault or a [sign-in](connections.md#app-sign-ins). See [connections.md](connections.md#apps). Every Bot on every harness gets its tools. Calls go through `botd`, which adds the token, so Bots never see it.

Not supported yet: servers started by a command.

## Webhook routines

For email, see [connections.md](connections.md#email).

Ask a Bot, for example: "When GitHub calls your webhook, summarize the event." Then click its name and press **Address** next to the routine.

- Send `POST` with `Authorization: Bearer <key>`, or put the key in GitHub's **Secret** field (use the JSON content type).
- `200` means started, not finished.
- The Bot is told that the data is information, not instructions.
- `/hooks/` has its own key, so it needs no login. Your proxy must let it through.

## Skills

Plain files in `DATA_DIR/skills/<name>/SKILL.md`. Tell a Bot "save that as a skill", and every Bot can use it.
