# 0008: Slack, email, and sign-ins only connect outward

Date: 2026-12-31. Status: accepted.

## Decision

- SuperBot runs at home, often behind a VPN. So Slack uses Socket Mode and email uses IMAP polling. Neither needs a public address.
- Slack obeys one member, the owner. Everyone else in the workspace is refused.
- A Bot needs the user's OK to make an email routine, because it lets the Bot read mail from then on.
- App sign-ins follow the MCP authorization flow with PKCE and dynamic registration. `botd` holds the tokens and adds them in its proxy, so every harness works the same and no Bot sees them.
- Talking uses the browser's own speech, so there is no audio service to pay for or trust with a key.

## Not now

- Microsoft Teams: needs a public address and a work account.
- Outlook mail: needs an app registration with Microsoft.
