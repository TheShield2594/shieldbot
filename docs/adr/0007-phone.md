# 0007: The phone app is the web app

Date: 2026-12-31. Status: accepted.

## Decision

- The web app installs on the home screen and gets Web Push. That covers iPhone and Android with one codebase.
- The iPhone app is a thin Swift shell around the same web app. It exists for TestFlight and Apple's own notifications. No screens are written twice.
- `botd` sends notifications itself, to browsers (Web Push) and to Apple (APNs). There is no relay service, so each person needs their own Apple key for the iPhone app.
- Login is a signed cookie. HTTP Basic doesn't work well in installed apps.

## Second person

Each person runs their own SuperBot: own container, volumes, password, and agent login. Bots in one SuperBot share a Linux user, so accounts inside one server would not keep two people's files and logins apart.
