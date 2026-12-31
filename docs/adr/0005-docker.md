# 0005: Docker runs botd and the agents in one container

Date: 2026-12-31. Status: accepted.

## Decision

- One image holds `botd`, `botctl`, and the three harness CLIs, at pinned versions. `botd` starts the CLIs as child processes, so they must share a container.
- It runs as a normal user, because Claude Code refuses to skip permissions as root.
- Three volumes: data, workspace, and home (agent logins).
- Compose requires `AUTH_PASSWORD` and publishes the port on 127.0.0.1 only.

## Not included: screens

Chrome's sandbox needs extra container permissions, and the live view listens on 127.0.0.1 with one port per screen, so a proxy has to run inside the container. We leave screens out rather than ship Chrome without its sandbox.
