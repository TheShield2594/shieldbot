# 0006: Approvals use each harness's own hooks, and rules decide

Date: 2026-12-31. Status: accepted.

## Decision

- Each adapter plugs `botctl guard` into its harness: a `PreToolUse` hook in Claude Code and Codex, a small extension in Pi. The server decides. If the check fails, the call is blocked.
- Fixed rules in Rust (`approvals.rs`) decide, not a model. They are fast, free, testable, and the same on every harness.
- Each Bot has its own API token and can only call what it needs. It can't answer its own cards, change rules, or read settings.
- `botd` runs commands that need a secret, and proxies app traffic, so secrets don't reach the Bot.

## Limits

- Rules read command text. They miss what scripts and website clicks do.
- Bots share one Linux user with `botd`. Real isolation needs a separate user per Bot.
