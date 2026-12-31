# 0009: Ready-made apps: direct first, Composio for the rest

Date: 2026-12-31. Status: accepted.

## Decision

- Many services now run an official MCP server that lets new programs register themselves. SuperBot keeps a short list of these (`directory.rs`) and connects directly. No account, no cost, nobody in between.
- Google, Microsoft, Slack, GitHub, and others don't allow that. Each self-hoster would need their own reviewed developer app. For these we use Composio, as an option: the user brings a key.
- `botd` holds the Composio key and proxies the calls, so it works the same on every harness.
- Bots get one locked session: only connected apps, no code sandbox, no raw requests, no paid tools, no connecting.
- Composio runs all app tools through one general tool. Approvals look inside it, so the card and the rules are about `GMAIL_SEND_EMAIL`, not "execute". A call we can't read in full doesn't run.

## Trade-off

Composio holds those sign-ins and sees that data. The Apps page says so before the user pastes a key.

## Not now

- Our own Google and Microsoft sign-in, so Gmail works without Composio.
- Routines started by app events. Composio sends these to a public address.
- Two accounts for one app.
