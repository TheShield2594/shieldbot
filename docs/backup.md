# Backups

A backup is one `.tar.gz` file. You can make it while SuperBot runs.

| In it | Not in it |
| --- | --- |
| Chats, Bots, memory, routines, rules, connections | `.env`, with your `VAULT_KEY` |
| Files from chat and the Bots' workspace | Agent logins, like Claude Code's |
| The Bots' browser sign-ins | `node_modules`, `__pycache__`, and `.cache` folders |
| Saved secrets, encrypted with your `VAULT_KEY` | |

Keep it private: everything but the saved secrets can be read by whoever has the file. Keep a copy of `VAULT_KEY` in your password manager.

## Make one

- **In the app:** Settings, **Backup**, **Download a backup**.
- **In Docker:**

  ```sh
  docker compose exec -T superbot botd backup - > superbot-backup.tar.gz
  ```

- **Without Docker,** with your `.env` loaded:

  ```sh
  ./target/release/botd backup superbot-backup.tar.gz
  ```

## Every day

In Docker this is on. SuperBot keeps the last 7 (`BACKUP_KEEP`) in the `backups` volume. If one fails, your main Bot tells you.

That volume is on the same disk as everything else, so it doesn't help if the disk dies. Use a folder on another disk, a network drive, or one that syncs to the cloud. Set it in `.env`, make it writable for the container's user, and start again:

```sh
# .env
BACKUP_FOLDER=/mnt/backup/superbot
```

```sh
sudo install -d -o 1000 -g 1000 /mnt/backup/superbot
docker compose up -d
```

Without Docker, set `BACKUP_DIR`.

## Restore

This works on the same server or a new one. Set up `.env` first, with the old `VAULT_KEY`.

```sh
docker compose stop
docker compose run --rm -T --entrypoint botd superbot restore - < superbot-backup.tar.gz
docker compose up -d
```

Without Docker: stop `botd`, then run `./target/release/botd restore superbot-backup.tar.gz`.

- A damaged file changes nothing. SuperBot checks it all before it starts.
- What was there before moves to a folder named `replaced-<date>`. Delete it when all is well.
- On a new server, [log in to your agent](docker.md#log-in-to-an-agent) again.
- Tasks that were waiting when you made the backup don't run.
- Turn off the old server first. Otherwise both run your routines.
