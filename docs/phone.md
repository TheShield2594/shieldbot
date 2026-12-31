# SuperBot on your phone

Two ways. Both need your server on an `https://` address.

- **Home screen app:** free, two minutes, works on iPhone and Android.
- **iPhone app:** the same app through TestFlight. Needs a Mac and the paid Apple Developer Program.

Start with the first. You can switch later without losing anything, because everything lives on your server.

## 1. An https address

The simplest private way is [Tailscale](https://tailscale.com): only your own devices can reach the server. Install it on the server and on your phone, sign in on both, then run this on the server:

```sh
tailscale serve --bg 3000
```

It prints an address like `https://<server>.<tailnet>.ts.net`. A normal domain with Caddy in front works too ([backend.md](backend.md)). GitHub and other outside services can't reach a Tailscale address, so routine webhooks need a public one.

## 2a. Home screen app

- **iPhone or iPad:** open the address in Safari, tap **Share**, then **Add to Home Screen**. Open SuperBot from the new icon and log in.
- **Android:** open it in Chrome, then menu, **Add to Home screen**.

In SuperBot, open Settings (bottom left), **This device**, **Turn on notifications**, then **Send a test**.

You get a notification when a Bot finishes or needs you, unless you read it within a few seconds. The text is encrypted; Apple and Google can't read it.

## 2b. iPhone app through TestFlight

The app in `ios/` shows your server's web app and adds Apple notifications. You need Xcode 16 or later.

1. Create `ios/Local.xcconfig` (it stays out of git) with your team ID and a bundle ID nobody else uses:

   ```
   TEAM_ID = ABCDE12345
   BUNDLE_ID = com.yourname.superbot
   ```

2. In [App Store Connect](https://appstoreconnect.apple.com), create an app with that bundle ID. If it isn't in the list, first run the app once on your phone from Xcode, which registers it.
3. Open `ios/SuperBot.xcodeproj`. Choose **Any iOS Device**, then **Product**, **Archive**, **Distribute App**, **TestFlight & App Store**. For each later upload, raise the target's Build number.
4. In App Store Connect, under **TestFlight**, add yourself as an internal tester. Internal testers don't wait for Apple's review. Someone else can be an internal tester too, once you add them under **Users and Access**.
5. Builds expire after 90 days. Upload a new one before that.

For notifications, make a key in your Apple Developer account: **Certificates, IDs & Profiles**, **Keys**, **+**, **Apple Push Notifications service**. Download the `.p8` file and put it in the server's `.env`, the key on one line without its `BEGIN` and `END` lines:

```
APNS_KEY=MIGTAgEA...
APNS_KEY_ID=<the key's ID>
APNS_TEAM_ID=<your team ID>
APNS_TOPIC=<your bundle ID>
```

Restart SuperBot. Then in the app: Settings, **This device**, **Turn on notifications**. Apple can read the text of these notifications, unlike those of the home screen app.
