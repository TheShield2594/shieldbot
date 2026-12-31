# Apps, Slack, and email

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
     "oauth_config": { "scopes": { "bot": ["app_mentions:read", "chat:write", "files:read", "files:write", "im:history"] } },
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
- Files work both ways, up to 250 MB. If you set up Slack before this worked, add the scopes `files:read` and `files:write` under **OAuth & Permissions** and install the app again.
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

## Apps

Open Settings, **Apps**, find an app, and press **Connect**. Every Bot can use it from its next message. You can also just ask a Bot for something that needs an app: it gives you a link to connect it.

There are two kinds:

| | Direct | Through Composio |
| --- | --- | --- |
| Which | About 60 apps with an official server, like Notion, Trello, Linear, Canva, Dropbox, Stripe, PayPal, Robinhood, Coinbase | Gmail, Google Calendar and Drive, Outlook, Teams, Slack, GitHub, HubSpot, Salesforce, and 1,000 more |
| Setup | None | A free [Composio](https://dashboard.composio.dev) account and its project API key |
| Who holds the sign-in | Your SuperBot, encrypted | Composio |
| Who sees the data | You and the app | Composio too: every call goes through it |

To turn on Composio, make a project API key on its dashboard and paste it under Settings, **Apps**. It costs nothing up to a monthly number of calls; see their pricing page.

Good to know:

- Bots only reach the Composio apps you connected. They can't connect apps, run code at Composio, or use its paid tools.
- Reading runs by itself. Anything else, like sending, booking, or buying, shows you a card with the real action first. Rules can name an app's tools: `GMAIL_*`.
- For Composio apps, "reading" is what Composio marks as read-only. For direct apps, it is judged by the tool's name, like `list_issues`.
- Think twice before you choose "Always allow" for an app that moves money.
- Some apps have no ready sign-in at Composio, like X and Xero. They need your own developer app, set up on Composio's dashboard.
- One account per app.
- Sign-ins need SuperBot at an `https://` address (see [phone.md](phone.md)) or on `localhost`. Many services refuse others.

### App sign-ins

For an MCP server that isn't in the list: add it at the bottom of the same page, without a token, then press **Sign in**. You sign in on the app's website. SuperBot keeps the access encrypted and renews it. Bots never see it.

Some services only accept programs they know. SuperBot then says so. Use Composio, or make a token on their website and save it in the Vault.

## Talking

With nothing typed, press the blue button next to the message box. SuperBot listens, answers aloud, and listens again. Tap the text to interrupt it, or press **End**.

- Approval cards always need a tap.
- It ends by itself after a while without speech. It stops when the phone locks.
- It needs a browser with speech recognition, like Safari or Chrome. The browser may send the audio to Apple or Google.
