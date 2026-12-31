# Slack, email, and app sign-ins

Everything here is under **Settings** in the web app and needs the Vault (`VAULT_KEY`). None of it needs a public address, so it works behind Tailscale.

## Slack

Message a Bot in a DM, or mention it in a channel. Answers and approval cards come back to Slack. Only you can use it: it refuses everyone else.

1. On [api.slack.com/apps](https://api.slack.com/apps), choose **Create New App**, **From a manifest**, pick your workspace, and paste this as JSON:

   ```json
   {
     "display_information": { "name": "SuperBot" },
     "features": {
       "app_home": { "messages_tab_enabled": true, "messages_tab_read_only_enabled": false },
       "bot_user": { "display_name": "SuperBot", "always_online": true }
     },
     "oauth_config": { "scopes": { "bot": ["app_mentions:read", "chat:write", "im:history"] } },
     "settings": {
       "event_subscriptions": { "bot_events": ["app_mention", "message.im"] },
       "interactivity": { "is_enabled": true },
       "socket_mode_enabled": true
     }
   }
   ```

2. Under **Basic Information**, **App-Level Tokens**, make a token with the scope `connections:write`. It starts with `xapp-`.
3. Under **Install App**, install it. Copy the **Bot User OAuth Token**, which starts with `xoxb-`.
4. In SuperBot, save both under Settings, **Vault**, for example as `SLACK_APP` and `SLACK_BOT`.
5. In Slack, open your profile, press the three dots, and choose **Copy member ID**.
6. In SuperBot, open Settings, **Connections**, and fill in the Slack form.

Good to know:

- Whoever controls your Slack account can command the Bot and approve its actions.
- Write `stop` to stop the current task.
- One Bot answers in Slack. It can ask the others.
- Files you attach in Slack don't reach the Bot.
- What a routine writes goes to the web app and your phone's notifications, not to Slack.

## Email

A routine can start when an email arrives. SuperBot checks the inbox once a minute over IMAP. It only reads: nothing is marked, moved, or sent.

1. Make an app password at your mail provider. Gmail and iCloud need two-factor login turned on first. Outlook.com and Microsoft 365 don't accept app passwords here, so they don't work yet.
2. Save it under Settings, **Vault**, for example as `MAIL_PASSWORD`.
3. Under Settings, **Connections**, fill in the email form. Servers: `imap.gmail.com`, `imap.mail.me.com` (iCloud), `imap.fastmail.com`.
4. Tell a Bot, for example: "When an email from my kid's school arrives, tell me what I need to do."

You approve each email routine first, because it gives the Bot a copy of every email that matches.

- The Bot gets the sender, date, subject, and text. Attachments are only listed.
- A sender's address can be faked, and anyone can write to you. The Bot is told that the email is information, not instructions, and risky actions still ask you.
- Keep the sender narrow. `*` lets a Bot read all your mail, login codes included.

## App sign-ins

For an app (MCP server) with its own login page: add it under Settings, **Apps**, without a token, then press **Sign in**. You sign in on the app's website. SuperBot keeps the access encrypted and renews it. Bots never see it.

Some services only accept programs they know. SuperBot then says so. Make a token on their website and save it in the Vault instead.

## Talking

With nothing typed, press the blue button next to the message box. SuperBot listens, answers aloud, and listens again. Tap the text to interrupt it, or press **End**.

- Approval cards always need a tap.
- It ends by itself after a while without speech. It stops when the phone locks.
- It needs a browser with speech recognition, like Safari or Chrome. The browser may send the audio to Apple or Google.
