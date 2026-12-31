# 0004: Animated avatars from Open Bot Avatar

Date: 2026-12-31. Status: accepted.

## Decision

- The web app offers the 7 example avatars from [Open Bot Avatar](https://github.com/DominikScholz/open-bot-avatar) (MIT) next to our 12 robots. The robots stay the default look.
- We keep one bundled file in the repo, `web/open-bot-avatar.js`, embedded in `botd` like the rest of the web app. No CDN, no npm step in the build.
- An avatar is still just a Bot's `shape` and `color`. No database change.
- The avatar shows the Bot's state: idle, thinking, working, waiting (open question), or blocked (last run failed).

## Why

- It has no dependencies and only the browser can run it, so it is a fair exception to Rust first.
- We bundle only the flat look. The fluffy and glass looks need WebGL and more code.

## Updating the file

`entry.js`:

```js
export { examples, renderAvatarSvg } from "open-bot-avatar";
export { mountAvatar } from "open-bot-avatar/dom";
```

```sh
npm install open-bot-avatar@0.5.2 esbuild
npx esbuild entry.js --bundle --format=esm --minify --target=es2022 --legal-comments=none --outfile=out.js
```

Put the header comment (version and MIT license) back on top of `out.js`. If the example ids change, update `SHAPES` in `server/src/main.rs`.
