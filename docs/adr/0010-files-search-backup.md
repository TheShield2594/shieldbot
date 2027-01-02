# 0010: Files, search, and backups

Date: 2026-12-31. Status: accepted.

## Files

- A Bot gets a file's path. All harnesses can open paths; each has its own way to attach files, and some have none.
- SuperBot keeps its own read-only copy, so the chat stays intact when a Bot changes its files.
- `botctl send` uploads the content. If it sent a path, the server would read files for a Bot, some of which the Bot can't read itself.
- Files come from Bots and strangers. Web pages and SVGs open with a `sandbox` policy: they can't use the user's login. Unknown types only download.

## Search

- SQLite's own full-text index, kept up to date by triggers. No extra service.

## Backups

- One archive made by `botd` itself. Copying the live database files can give a broken copy.
- It holds the harness sessions but not their logins.
- Restore runs from the command line with the server stopped. It moves the old data aside and never deletes it.
