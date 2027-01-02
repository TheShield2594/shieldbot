// Thin client: all state lives on the server. Live updates come over /api/events.
import { examples, mountAvatar, renderAvatarSvg } from "./open-bot-avatar.js";

// Bot avatars: soft "Squish" robots. One body color, plus a dark visor with two eyes.
// Each shape is (color, face) => SVG. face is the visor function, or none() for the bare silhouette.
const DARK = "#141414";
const rect = (x, y, w, h, rx, f) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${rx}" fill="${f}"/>`;
const circ = (cx, cy, r, f) => `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${f}"/>`;
const ell = (cx, cy, rx, ry, f, rot = 0) => `<ellipse cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" fill="${f}" transform="rotate(${rot} ${cx} ${cy})"/>`;
const path = (d, f, round = 0) => `<path d="${d}" fill="${f}"${round ? ` stroke="${f}" stroke-width="${round}" stroke-linejoin="round"` : ""}/>`;
const tilt = (deg, s) => `<g transform="rotate(${deg} 24 24)">${s}</g>`;
const nub = (x, y, h, f) => rect(x - 1.3, y - h, 2.6, h + 2, 1.3, f) + circ(x, y - h, 3, f);
const visor = (k) => (x, y, w, h) => {
  const s = h / 12, g = w * 0.22, eye = (ex) => rect(ex - 1.5 * s, y - 2.9 * s, 3 * s, 5.8 * s, 1.5 * s, k);
  return rect(x - w / 2, y - h / 2, w, h, h / 2, DARK) + eye(x - g) + eye(x + g);
};
const none = () => "";
const GEAR = Array.from({ length: 97 }, (_, i) => {
  const a = (i / 96) * Math.PI * 2, r = 18.5 + 2.6 * Math.cos(8 * a);
  return `${i ? "L" : "M"}${(24 + r * Math.sin(a)).toFixed(2)} ${(24 - r * Math.cos(a)).toFixed(2)}`;
}).join("") + "Z";

// Order matters: the New Bot window shows them in this order.
const SHAPES = {
  waddle: (k, f) => nub(24, 9, 3, k) + ell(16.5, 41, 5.5, 3, k) + ell(31.5, 41, 5.5, 3, k) + circ(24, 24, 16.5, k) + f(24, 24, 23, 12),
  drop: (k, f) => path("M24 6c9 0 15 12 17 22 2 10-6 15-17 15S5 38 7 28C9 18 15 6 24 6z", k) + f(24, 27, 22, 12),
  cloud: (k, f) => nub(26, 12, 6, k) + circ(15, 27, 10, k) + circ(26, 22, 12, k) + circ(35, 29, 9, k) + rect(5, 27, 38, 15, 7.5, k) + f(24, 30, 22, 11),
  bean: (k, f) => nub(20, 9, 5, k) + ell(24, 26, 20, 14, k, -12) + f(24, 26, 23, 12),
  onigiri: (k, f) => path("M24 9L41 38H7Z", k, 12) + f(24, 30, 20, 11),
  peanut: (k, f) => nub(24, 11, 4, k) + circ(15, 26, 12, k) + circ(33, 26, 12, k) + rect(15, 17, 18, 18, 0, k) + f(24, 25, 26, 12),
  pebble: (k, f) => path("M9 16C13 8 30 4 38 11s7 22-3 29-26 5-29-7c-1-6 1-13 3-17z", k) + f(25, 25, 23, 12),
  square: (k, f) => tilt(12, nub(24, 9, 4, k) + rect(8, 9, 32, 32, 12, k) + f(24, 25, 22, 12)),
  jelly: (k, f) => tilt(18, ell(24, 25, 13.5, 19, k) + f(24, 22, 19, 11)),
  gem: (k, f) => path("M24 7L40.5 18.5L34.5 40H13.5L7.5 18.5Z", k, 9) + f(24, 26, 22, 12),
  gear: (k, f) => path(GEAR, k) + f(24, 24, 24, 12),
  heart: (k, f) => path("M24 42L7 25A9.5 9.5 0 0 1 24 13A9.5 9.5 0 0 1 41 25Z", k, 6) + f(24, 25, 22, 11),
};
// Shapes from before the robots, so existing Bots keep a similar look.
const OLD_SHAPES = { round: "waddle", star: "gear", flower: "gear", scallop: "gear", splat: "gear", blob: "pebble", egg: "drop", wide: "bean", triangle: "onigiri", pentagon: "gem", hexagon: "gem" };

// Animated avatars from Open Bot Avatar. Same (color, shape) as the robots; keep the ids in sync with SHAPES in main.rs.
const ANIMATED = Object.fromEntries(examples.map((d) => [d.id, d]));

// ring: draw a selection outline that follows the shape.
function avatar(color, shape = "waddle", size = 48, ring = false) {
  if (ANIMATED[shape]) return `<span class="avatar animated ${ring ? "ring" : ""}" style="width:${size}px;height:${size}px">${renderAvatarSvg(ANIMATED[shape], { color })}</span>`;
  const draw = SHAPES[shape] ?? SHAPES[OLD_SHAPES[shape]] ?? SHAPES.waddle;
  const scaled = (k, s) => `<g transform="translate(24 24) scale(${k}) translate(-24 -24)">${s}</g>`;
  const body = draw(color, visor(color));
  return `<svg class="avatar" viewBox="0 0 48 48" width="${size}" height="${size}" style="stroke:none;width:${size}px;height:${size}px;overflow:visible">
    ${ring ? scaled(1.1, draw("#4a4a4a", none)) + scaled(1.02, draw("#1f1f1f", none)) + scaled(.86, body) : body}
  </svg>`;
}

// What a Bot is doing, as an avatar state.
function avatarState(b) {
  if (b.attention === "question") return "waiting"; // first: a Bot waiting on a handoff is still "working"
  if (b.working) return b.status === "Thinking" ? "thinking" : "working";
  return b.attention === "error" ? "blocked" : "idle";
}

// A Bot's avatar in one place on the page (slot). Animated ones start as an empty box that syncAvatars() fills.
const live = new Map(); // "slot:botId" -> { host, mounted, key }
function botAvatar(b, slot, size) {
  if (!ANIMATED[b.shape]) return avatar(b.color, b.shape, size);
  const data = { shape: b.shape, color: b.color, state: avatarState(b) };
  return `<span class="avatar animated" data-live="${esc(`${slot}:${b.id}`)}" data-options="${esc(JSON.stringify(data))}" style="width:${size}px;height:${size}px"></span>`;
}

// Call after replacing HTML: moves running avatars into their new boxes, so a re-render never restarts them.
function syncAvatars() {
  for (const box of document.querySelectorAll("[data-options]")) {
    const id = box.dataset.live, key = box.dataset.options;
    const a = live.get(id);
    if (a?.host === box) continue;
    const { shape, color, state } = JSON.parse(key);
    const options = { definition: ANIMATED[shape], color, state };
    if (!a) {
      live.set(id, { host: box, key, mounted: mountAvatar(box, { ...options, label: "", followPointer: true }) });
      continue;
    }
    box.replaceWith(a.host);
    if (a.key !== key) { a.key = a.host.dataset.options = key; a.mounted.update(options); }
  }
  for (const [id, a] of live) if (!a.host.isConnected) { a.mounted.destroy(); live.delete(id); }
}

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

// Small, safe Markdown: escape first, then add formatting.
function md(src) {
  const blocks = [];
  let s = esc(src).replace(/```[^\n]*\n([\s\S]*?)```/g, (_, code) => `\u0000${blocks.push(code) - 1}\u0000`);
  const inline = (t) => t
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^*])\*([^*\n]+)\*/g, "$1<em>$2</em>")
    .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>')
    .replace(/\[([^\]]+)\]\(\/\?app=([\w -]+)\)/g, '<a href="/?app=$2">$1</a>')
    .replace(/(^|[\s(])(https?:\/\/[^\s<)]+)/g, '$1<a href="$2" target="_blank" rel="noopener">$2</a>');
  return s.split(/\n{2,}/).map((para) => {
    const lines = para.split("\n");
    if (/^\u0000\d+\u0000$/.test(para.trim())) return para.trim();
    if (lines.every((l) => /^\s*[-*] /.test(l))) return `<ul>${lines.map((l) => `<li>${inline(l.replace(/^\s*[-*] /, ""))}</li>`).join("")}</ul>`;
    if (lines.every((l) => /^\s*\d+[.)] /.test(l))) return `<ol>${lines.map((l) => `<li>${inline(l.replace(/^\s*\d+[.)] /, ""))}</li>`).join("")}</ol>`;
    const h = para.match(/^#{1,4} (.*)$/);
    if (h && lines.length === 1) return `<p><strong>${inline(h[1])}</strong></p>`;
    return `<p>${lines.map(inline).join("<br>")}</p>`;
  }).join("").replace(/\u0000(\d+)\u0000/g, (_, i) => `<pre><code>${blocks[i]}</code></pre>`);
}

async function api(method, path, body) {
  const res = await fetch(path, {
    method,
    headers: body ? { "content-type": "application/json" } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  if (res.status === 401) location.reload(); // signed out: shows the login page
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

// State
let me = { name: "" };
let harnesses = [];
let defaultHarness = "claude";
let bots = [];
const messages = {}; // botId -> array, loaded on first open
const drafts = {}; // botId -> streaming text
let activeId = localStorage.getItem("activeBot");
let filter = "";
let found = []; // messages that match the search
let showHidden = false;

const bot = (id) => bots.find((b) => b.id === id);
const primary = () => bots.find((b) => b.primary);

function upsertBot(b) {
  const i = bots.findIndex((x) => x.id === b.id);
  if (i >= 0) bots[i] = { ...bots[i], ...b }; else bots.push(b);
}

// Sidebar
function renderSidebar() {
  const p = primary();
  $("primary-bot").innerHTML = p ? `<div class="avatar-wrap">${botAvatar(p, "list", 82)}
    <span class="badge"><svg viewBox="0 0 24 24"><path d="M12 2l3 7 7 .6-5.3 4.7 1.6 7.2L12 17.8 5.7 21.5l1.6-7.2L2 9.6 9 9z"/></svg></span>
    ${p.unread && p.id !== activeId ? '<span class="unread"></span>' : ""}</div>
    <span>${esc(p.name)}</span>` : "";
  $("primary-bot").classList.toggle("active", p?.id === activeId);

  const q = filter.toLowerCase();
  const list = bots.filter((b) => q ? true : !b.primary && b.hidden === showHidden)
    .filter((b) => !q || b.name.toLowerCase().includes(q) || (b.preview || "").toLowerCase().includes(q));
  $("bot-list").innerHTML = list.map((b) => `<button class="bot-row ${b.id === activeId ? "active" : ""}" data-id="${b.id}">
      ${botAvatar(b, "list", 52)}
      <div class="meta"><div class="name">${esc(b.name)}</div>
        <div class="preview">${b.working ? `<em>${esc(b.status || "Working")}…</em>` : esc(b.preview || "")}</div></div>
      ${b.unread && b.id !== activeId ? '<span class="unread"></span>' : ""}
    </button>`).join("") || (showHidden && !q ? '<div class="empty">No hidden Bots.</div>' : "");
  if (q) {
    // The server marks matches with \u0001 and \u0002.
    const hit = (t) => esc(t).replace(/\u0001/g, "<mark>").replace(/\u0002/g, "</mark>");
    $("bot-list").innerHTML += found.map((m) => `<button class="hit" data-msg="${m.id}" data-bot="${esc(m.botId)}">
      <span class="hit-top"><b>${esc(m.role === "user" ? `You to ${bot(m.botId)?.name ?? "a Bot"}` : bot(m.botId)?.name ?? "A Bot")}</b><span>${when(m.at)}</span></span><span class="hit-text">${hit(m.text)}</span></button>`).join("")
      || (list.length ? "" : '<div class="empty">Nothing found.</div>');
  }

  const hidden = bots.filter((b) => b.hidden).length;
  $("hidden-label").textContent = showHidden ? "Back to Bots" : "Hidden Bots";
  $("hidden-count").textContent = showHidden ? "" : hidden;
  $("me-name").textContent = me.name;
  $("me-avatar").textContent = (me.name || "?")[0].toUpperCase();
  syncAvatars();
}

/** A routine's schedule in words. Unusual ones stay as they are. */
function cronText(cron) {
  const [min, hour, dom, mon, dow] = cron.split(/\s+/);
  const num = (x) => /^\d+$/.test(x);
  const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
  if (mon !== "*") return cron;
  if (hour === "*" && dom === "*" && dow === "*") {
    if (min === "*") return "Every minute";
    if (/^\*\/\d+$/.test(min)) return `Every ${min.slice(2)} minutes`;
    if (num(min)) return `Every hour at :${min.padStart(2, "0")}`;
  }
  if (!num(min) || !hour.split(",").every(num)) return cron;
  const at = hour.split(",").map((h) => new Date(2000, 0, 1, h, min).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })).join(" and ");
  if (dom === "*" && dow === "*") return `Every day at ${at}`;
  if (dom === "*" && dow === "1-5") return `Weekdays at ${at}`;
  if (dom === "*" && dow.split(",").every((d) => num(d) && d < 8)) return `${dow.split(",").map((d) => DAYS[d]).join(", ")} at ${at}`;
  if (dow === "*" && num(dom)) return `Day ${dom} of each month at ${at}`;
  return cron;
}

// Chat
const ACTIONS = `<div class="actions">
  <button title="Copy" data-act="copy"><svg viewBox="0 0 24 24"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"/></svg></button>
</div>`;

function when(ts) {
  const d = new Date(ts);
  const today = new Date(); today.setHours(0, 0, 0, 0);
  const day = new Date(d); day.setHours(0, 0, 0, 0);
  const diff = (today - day) / 86400000;
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (diff === 0) return `Today ${time}`;
  if (diff === 1) return `Yesterday ${time}`;
  return `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${time}`;
}

/** An email a Bot wants to send. */
const MAIL_FIELDS = { to: "To", cc: "Cc", bcc: "Bcc", subject: "Subject" };
function mailCard(q) {
  const d = q.draft;
  const rows = Object.entries(MAIL_FIELDS).filter(([k]) => d[k]).map(([k, label]) => `<div><span>${label}</span><b>${esc(d[k])}</b></div>`).join("");
  return `<div class="mail">
      <div class="mail-head">${rows}</div>
      ${d.body != null ? `<div class="mail-body">${esc(d.body)}</div>` : ""}
      ${d.other ? `<div class="mail-other">${esc(d.other)}</div>` : ""}
    </div>
    ${q.edited ? `<div class="from">You edited this email.</div>` : `<details><summary>What the Bot wrote, in full</summary><pre><code>${esc(q.detail)}</code></pre></details>`}
    ${q.picked == null ? `<button class="mail-edit">Edit</button>` : ""}`;
}

function renderMessage(m, prev) {
  let out = !prev || m.at - prev.at > 30 * 60000 ? `<div class="timestamp">${when(m.at)}</div>` : "";
  if (m.role === "routine") return out + `<div class="timestamp routine">Routine · ${esc(m.text.split(/\n\n\[(?:webhook|outside) data /)[0])}</div>`;
  if (m.role === "peer" || m.role === "reply") {
    const who = bot(m.fromBot)?.name || "another Bot";
    const label = m.role === "peer" ? `From ${esc(who)}` : `Reply from ${esc(who)}`;
    return out + `<div class="msg-row peer"><div class="bubble"><div class="from">${label}</div>${md(m.text)}</div></div>`;
  }
  const files = m.files?.length ? `<div class="msg-row ${m.role === "user" ? "user" : "bot"}"><div class="files">${m.files.map((f) => fileCard(m.botId, f)).join("")}</div></div>` : "";
  if (m.role === "user") return out + files + (m.text ? `<div class="msg-row user"><div class="bubble">${esc(m.text).replace(/\n/g, "<br>")}</div></div>` : "");
  out += files;
  if (m.text) {
    out += `<div class="msg-row bot" data-id="${m.id}"><div class="bubble ${m.error ? "error" : ""}">${md(m.text)}</div>${ACTIONS}</div>`;
  }
  if (m.question) {
    const q = m.question;
    out += `<div class="msg-row bot"><div class="bubble question ${q.picked != null ? "answered" : ""}" data-id="${m.id}">
      <h4>${esc(q.title)}</h4>
      ${q.draft ? mailCard(q) : q.approval ? `<div class="from">${esc(q.tool)}</div><pre><code>${esc(q.detail)}</code></pre>` : ""}
      ${q.routine ? `<div><b>${esc(q.routine.name)}</b><div class="from">${esc(cronText(q.routine.cron))}</div><p>${esc(q.routine.instruction).replace(/\n/g, "<br>")}</p></div>` : ""}
      ${q.picked === -1 ? `<div class="from">Expired. It didn't run.</div>` : ""}
      ${q.handoff && q.picked == null ? `<button class="open-screen">Open screen</button>` : ""}
      ${q.options.map((o, k) => `<button class="option ${q.picked === k ? "picked" : ""}" data-k="${k}">
        <span class="key">${"ABCDEF"[k]}</span>${esc(o)}</button>`).join("")}
    </div></div>`;
  }
  return out;
}

// Files in chat. The server sets what each may do; anything it doesn't know only downloads.
const sizeText = (n) => (n < 1000 ? `${n} ${n === 1 ? "byte" : "bytes"}` : n < 1e6 ? `${Math.round(n / 1e3)} KB` : n < 1e9 ? `${(n / 1e6).toFixed(1)} MB` : `${(n / 1e9).toFixed(1)} GB`);
const fileUrl = (botId, id) => `/api/bots/${botId}/files/${id}`;
const fileCard = (botId, f) => {
  const data = `data-file="${esc(f.id)}" data-bot="${esc(botId)}" title="${esc(f.name)}"`;
  if (f.kind === "image") return `<button class="file image" ${data}><img src="${fileUrl(botId, f.id)}" alt="${esc(f.name)}" loading="lazy" /></button>`;
  return `<button class="file" ${data}><span class="ext">${esc((f.name.match(/\.(\w{1,5})$/)?.[1] ?? "file").toUpperCase())}</span>
    <span class="file-text"><b>${esc(f.name)}</b><span>${sizeText(f.size)}</span></span></button>`;
};

function save(url, name) {
  const a = Object.assign(document.createElement("a"), { href: url, download: name ?? "" });
  document.body.append(a);
  a.click();
  a.remove();
}

function openFile(botId, id) {
  const f = messages[botId]?.flatMap((m) => m.files ?? []).find((x) => x.id === id);
  if (!f) return;
  const url = fileUrl(botId, id);
  if (!f.kind) return save(`${url}?download`, f.name);
  const view = {
    image: () => Object.assign(new Image(), { src: url, alt: f.name }),
    video: () => Object.assign(document.createElement("video"), { src: url, controls: true, autoplay: true, playsInline: true }),
    audio: () => Object.assign(document.createElement("audio"), { src: url, controls: true, autoplay: true }),
  }[f.kind]?.() ?? Object.assign(document.createElement("iframe"), { title: f.name });
  if (view.tagName === "IFRAME") {
    if (f.kind !== "pdf") view.setAttribute("sandbox", f.kind === "html" ? "allow-scripts" : "");
    view.className = f.kind;
    view.src = url;
  }
  $("viewer-name").textContent = f.name;
  Object.assign($("viewer-save"), { href: `${url}?download`, download: f.name });
  $("viewer-body").replaceChildren(view);
  $("viewer").hidden = false;
  $("viewer-close").focus();
}
const closeViewer = () => { $("viewer").hidden = true; $("viewer-body").replaceChildren(); };
$("viewer-close").addEventListener("click", closeViewer);
$("viewer-body").addEventListener("click", (e) => { if (e.target === $("viewer-body")) closeViewer(); });

// Files waiting to be sent, per Bot.
const attached = {}; // botId -> [{ name, id?, error? }]
function renderAttached() {
  const list = attached[activeId] ?? [];
  $("attached").innerHTML = list.map((f, i) => `<span class="chip ${f.error ? "bad" : ""}" title="${esc(f.error ?? f.name)}"><span>${esc(f.name)}</span>${f.id || f.error ? "" : '<i class="spin"></i>'}
    <button type="button" data-drop="${i}" title="Remove">×</button></span>`).join("");
  $("attached").hidden = !list.length;
  document.body.classList.toggle("attaching", list.length > 0);
}
async function attach(files) {
  const id = activeId;
  const list = (attached[id] ??= []);
  if (list.length + files.length > 20) return alert("Send up to 20 files at a time.");
  await Promise.all([...files].map(async (file) => {
    const f = { name: file.name || "file" };
    list.push(f);
    renderAttached();
    try {
      if (file.size > 250 * 2 ** 20) throw new Error(`${f.name} is too large. Files can be up to 250 MB.`);
      const res = await fetch(`/api/bots/${id}/files?name=${encodeURIComponent(f.name)}`, { method: "POST", body: file });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) throw new Error(data.error || (res.status === 413 ? "Your proxy doesn't allow files this large." : `HTTP ${res.status}`));
      f.id = data.id;
    } catch (err) {
      f.error = err.message;
      if (list.includes(f)) alert(`Couldn't attach ${f.name}. ${err.message}`);
    }
    renderAttached();
  }));
}
$("attach").addEventListener("click", () => $("file-input").click());
$("file-input").addEventListener("change", (e) => { attach([...e.target.files]); e.target.value = ""; });
$("attached").addEventListener("click", (e) => {
  const b = e.target.closest("[data-drop]");
  if (b) { attached[activeId].splice(+b.dataset.drop, 1); renderAttached(); }
});
$("input").addEventListener("paste", (e) => {
  if (!e.clipboardData.files.length) return;
  e.preventDefault();
  attach([...e.clipboardData.files]);
});
const chatArea = document.querySelector(".chat");
const hasFiles = (e) => e.dataTransfer?.types.includes("Files");
for (const type of ["dragover", "dragleave", "drop"]) document.addEventListener(type, (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault(); // or the browser leaves SuperBot to open the file
  const on = chatArea.contains(e.target);
  chatArea.classList.toggle("dropping", type === "dragover" && on);
  if (type === "drop" && on) attach([...e.dataTransfer.files]);
});

function renderChat(keepScroll) {
  const b = bot(activeId);
  if (!b) { $("messages").innerHTML = ""; return; }
  const el = $("messages");
  const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
  $("bot-pill").innerHTML = `${botAvatar(b, "chat", 30)}<span>${esc(b.name)}</span><span class="harness">${esc(b.harness)}</span>`;
  $("input").placeholder = `Message ${b.name}`;
  const list = messages[b.id] || [];
  let html = list.map((m, i) => `<div class="msg" data-msg="${m.id}">${renderMessage(m, list[i - 1])}</div>`).join("");
  if (b.working && !past[b.id]) {
    const draft = drafts[b.id];
    if (draft) html += `<div class="msg-row bot"><div class="bubble">${md(draft)}</div></div>`;
    html += `<div class="msg-row bot"><div class="bubble typing"><span></span><span></span><span></span>
      <em class="status">${esc(b.status || "Working")}</em><button class="stop" id="stop">Stop</button></div></div>`;
  }
  el.innerHTML = html;
  syncAvatars();
  if ((!keepScroll || atBottom) && !past[b.id]) scrollToBottom(); else updateScrollBtn();
}

function scrollToBottom() {
  const el = $("messages");
  el.scrollTop = el.scrollHeight;
  updateScrollBtn();
}

function updateScrollBtn() {
  const el = $("messages");
  $("scroll-down").classList.toggle("show", !!past[activeId] || el.scrollHeight - el.scrollTop - el.clientHeight > 80);
}

// Older messages load when you scroll up. After jumping to a search result, `past` marks a
// chat that shows an old part of itself: newer messages load when you scroll down.
const past = {}, start = {}; // botId -> true; start: the very first message is loaded
let paging = false;
async function page(way) {
  const id = activeId, list = messages[id];
  if (paging || !list?.length || (way === "before" ? start[id] : !past[id])) return;
  paging = true;
  try {
    const more = await api("GET", `/api/bots/${id}/messages?${way}=${way === "before" ? list[0].id : list.at(-1).id}`);
    if (messages[id] !== list) return;
    if (way === "before") list.unshift(...more); else list.push(...more.filter((m) => m.id > list.at(-1).id));
    if (more.length < 100) { if (way === "before") start[id] = true; else delete past[id]; }
    if (id !== activeId) return;
    const el = $("messages"), was = el.scrollHeight, top = el.scrollTop;
    renderChat(true);
    el.scrollTop = way === "before" ? top + el.scrollHeight - was : top;
  } catch { /* the next scroll tries again */ } finally { paging = false; }
}
async function latest() {
  delete past[activeId];
  delete start[activeId];
  messages[activeId] = await api("GET", `/api/bots/${activeId}/messages`);
  renderChat();
}
/** Opens a chat at one message. */
async function jump(botId, id) {
  if (!messages[botId]?.some((m) => m.id === id)) {
    messages[botId] = await api("GET", `/api/bots/${botId}/messages?around=${id}`);
    past[botId] = true;
    delete start[botId];
  }
  setMobileChat(true);
  await open(botId);
  const row = document.querySelector(`#messages [data-msg="${id}"]`);
  row?.scrollIntoView({ block: "center" });
  row?.classList.add("found");
  setTimeout(() => document.querySelector(".found")?.classList.remove("found"), 2500);
}

async function open(id) {
  if (!bot(id)) id = primary()?.id;
  if (!id) return;
  activeId = id;
  localStorage.setItem("activeBot", id);
  voice?.check();
  if (!messages[id]) messages[id] = await api("GET", `/api/bots/${id}/messages`);
  markRead();
  renderAttached();
  render();
  if (details.open) openDetails(); // load the new Bot's routines
  if (!$("screen").hidden) loadScreen();
}

function markRead() {
  const b = bot(activeId);
  if (b?.unread && document.hasFocus()) {
    b.unread = false;
    api("POST", `/api/bots/${b.id}/read`).catch(() => {});
  }
}

const setMobileChat = (on) => document.body.classList.toggle("in-chat", on); // phones show the list or the chat

async function sendText(text, answer, files) {
  const b = bot(activeId);
  if (!b || !(text || files?.length)) return;
  try {
    await api("POST", `/api/bots/${b.id}/messages`, { text, answer, files });
    return true;
  } catch (err) {
    alert(err.message);
  }
}

function render(keepScroll) {
  renderSidebar();
  renderChat(keepScroll);
  renderModelBar();
  if (details.open && document.activeElement?.id !== "d-name") renderDetails();
}

// Model and effort picker above the input. Saved on the Bot, so each Bot keeps its own.
const modelLists = {}; // harness -> Promise<[{id, label, efforts}]>
let modelBarKey = "";
const cap = (s) => s.charAt(0).toUpperCase() + s.slice(1);

async function renderModelBar() {
  const first = bot(activeId);
  if (!first) return;
  modelLists[first.harness] ??= api("GET", `/api/harnesses/${first.harness}/models`).catch(() => []);
  const list = await modelLists[first.harness];
  const b = bot(activeId); // re-read: the Bot may have changed while loading
  if (!b || b.id !== first.id || b.harness !== first.harness) return;
  const key = [b.id, b.harness, b.model, b.effort, list.length].join("|");
  if (key === modelBarKey) return;
  modelBarKey = key;

  const all = [...new Set(list.flatMap((m) => m.efforts))];
  const models = [{ id: "", label: "Default model", efforts: all }, ...list];
  // A Bot saved with an alias (e.g. "opus") shows as its exact model.
  const isCurrent = (m) => m.id === (b.model || "") || (b.model && m.aliases?.includes(b.model));
  if (b.model && !list.some(isCurrent)) models.push({ id: b.model, label: b.model, efforts: all });
  const current = models.find(isCurrent);
  $("model-select").innerHTML = models.map((m) =>
    `<option value="${esc(m.id)}" ${m === current ? "selected" : ""}>${esc(m.label)}</option>`).join("");
  $("effort-select").innerHTML = ["", ...current.efforts].map((e) =>
    `<option value="${esc(e)}" ${e === (b.effort || "") ? "selected" : ""}>${e ? cap(e) : "Default effort"}</option>`).join("");
  $("effort-select").hidden = !current.efforts.length;
  $("model-bar").hidden = false;
}

async function saveModel(patch) {
  const b = bot(activeId);
  if (!b) return;
  try { upsertBot(await api("PATCH", `/api/bots/${b.id}`, patch)); } catch (err) { alert(err.message); }
  renderModelBar();
}

$("model-select").addEventListener("change", async (e) => {
  const b = bot(activeId);
  const list = await modelLists[b.harness];
  const m = list.find((x) => x.id === e.target.value);
  // Keep the effort only if the new model supports it.
  const effort = m && b.effort && !m.efforts.includes(b.effort) ? null : b.effort;
  saveModel({ model: e.target.value || null, effort });
});
$("effort-select").addEventListener("change", (e) => saveModel({ effort: e.target.value || null }));

// Live screen: the Bot's own desktop, streamed by voxl. View only until you take over.
let screenTimer = null;
function setTakeover(on) {
  $("screen-shield").hidden = on;
  $("screen-take").classList.toggle("on", on);
  $("screen-take").textContent = on ? "Give back" : "Take over";
}
async function loadScreen() {
  const id = activeId;
  $("screen-title").textContent = `${bot(id)?.name || "Bot"}'s screen`;
  const frame = $("screen-frame");
  try {
    const { url } = await api("GET", `/api/bots/${id}/screen`); // also keeps it running while you watch
    if (id !== activeId || $("screen").hidden) return;
    if (frame.dataset.url !== url) { frame.dataset.url = url; frame.src = url; setTakeover(false); }
    $("screen-msg").hidden = true;
  } catch (err) {
    frame.removeAttribute("src"); delete frame.dataset.url;
    $("screen-msg").textContent = err.message;
    $("screen-msg").hidden = false;
  }
}
function openScreen() {
  if (details.open) closeDetails(); // one right-hand panel at a time
  $("screen").hidden = false;
  loadScreen();
  clearInterval(screenTimer);
  screenTimer = setInterval(loadScreen, 60000);
}
function closeScreen() {
  $("screen").hidden = true;
  clearInterval(screenTimer);
  $("screen-frame").removeAttribute("src");
  delete $("screen-frame").dataset.url;
}
$("screen-btn").addEventListener("click", () => ($("screen").hidden ? openScreen() : closeScreen()));
$("screen-close").addEventListener("click", closeScreen);
$("screen-take").addEventListener("click", () => {
  const on = !$("screen-shield").hidden;
  setTakeover(on);
  if (on) $("screen-frame").focus();
});

// Live updates
let es = null;
function connect() {
  es?.close();
  es = new EventSource("/api/events");
  es.onmessage = (ev) => {
    const e = JSON.parse(ev.data);
    if (e.type === "resync") return void load(true);
    if (e.type === "message") {
      const list = messages[e.message.botId];
      if (list && !past[e.message.botId] && !list.some((m) => m.id === e.message.id)) list.push(e.message);
      if (e.message.role === "bot") delete drafts[e.message.botId];
      if (e.bot) upsertBot(e.bot);
      if (e.message.botId === activeId) markRead();
      voice?.heard(e.message);
    } else if (e.type === "messageUpdate") {
      const list = messages[e.message.botId];
      const i = list?.findIndex((m) => m.id === e.message.id) ?? -1;
      if (i >= 0) list[i] = e.message;
    } else if (e.type === "messageDeleted") {
      if (messages[e.botId]) messages[e.botId] = messages[e.botId].filter((m) => m.id !== e.id);
    } else if (e.type === "bot") {
      upsertBot(e.bot);
    } else if (e.type === "apps") {
      if (!$("settings").hidden && settings.tab === "apps") loadStore();
    } else if (e.type === "botDeleted") {
      bots = bots.filter((b) => b.id !== e.botId);
      if (activeId === e.botId) return void open(primary()?.id);
    } else if (e.type === "draft") {
      drafts[e.botId] = e.text;
    } else if (e.type === "status") {
      const b = bot(e.botId);
      if (b) { b.working = e.working; b.status = e.status; }
      if (!e.working) { delete drafts[e.botId]; voice?.idle(e.botId); }
    }
    render(true);
  };
  // Resync after a reconnect, in case events were missed.
  let opened = false;
  es.onopen = () => { if (opened) load(true); opened = true; };
}

// Phones cut the connection while the app is in the background.
document.addEventListener("visibilitychange", () => {
  if (document.hidden || !es) return;
  connect();
  load(true).catch(() => {});
});

async function load(refresh) {
  const state = await api("GET", "/api/state");
  me = state.me;
  harnesses = state.harnesses;
  defaultHarness = state.defaultHarness;
  bots = state.bots;
  if (refresh) for (const id of Object.keys(messages)) {
    if (past[id]) continue;
    const now = await api("GET", `/api/bots/${id}/messages`);
    // Keep older pages if nothing is missing in between.
    const seen = messages[id].some((m) => m.id === now[0]?.id);
    messages[id] = [...(seen ? messages[id].filter((m) => m.id < now[0].id) : []), ...now];
    if (!seen) delete start[id];
  }
  await open(activeId);
}

// Events
$("bot-list").addEventListener("click", (e) => {
  const hit = e.target.closest(".hit");
  if (hit) return void jump(hit.dataset.bot, +hit.dataset.msg).catch((err) => alert(err.message));
  const row = e.target.closest(".bot-row");
  if (row) { setMobileChat(true); open(row.dataset.id); }
});
// The email editor. Outside the chat, so new messages don't disturb what you type.
let mail = null; // { botId, m }
function openMail(id) {
  const m = messages[activeId]?.find((x) => x.id === id);
  if (!m || m.question.picked != null) return;
  const d = m.question.draft;
  mail = { botId: activeId, m };
  $("mail-title").textContent = d.save ? "Edit draft" : "Edit email";
  $("mail-send").textContent = d.save ? "Save" : "Send";
  for (const f of [...Object.keys(MAIL_FIELDS), "body"]) {
    const el = $("mail-" + f);
    el.value = d[f] ?? "";
    el.closest("label").hidden = d[f] == null; // this tool has no place for it
  }
  $("mail-note").hidden = !d.html;
  $("mail-error").hidden = true;
  $("mail-send").disabled = false;
  $("mail").hidden = false;
  if (matchMedia("(hover: hover)").matches) $(d.body == null ? "mail-to" : "mail-body").focus();
}
function closeMail() {
  const changed = [...Object.keys(MAIL_FIELDS), "body"].some((f) => $("mail-" + f).value !== (mail.m.question.draft[f] ?? "").replace(/\r\n?/g, "\n"));
  if (changed && !confirm("Close without sending? Your changes will be lost.")) return;
  $("mail").hidden = true;
  mail = null;
}
$("mail-close").addEventListener("click", closeMail);
$("mail-cancel").addEventListener("click", closeMail);
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && mail) closeMail(); });
$("mail-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const draft = {};
  for (const f of [...Object.keys(MAIL_FIELDS), "body"]) if (mail.m.question.draft[f] != null) draft[f] = $("mail-" + f).value;
  $("mail-send").disabled = true;
  try {
    await api("POST", `/api/bots/${mail.botId}/messages`, { text: "Send", answer: { messageId: mail.m.id, option: 0, draft } });
    $("mail").hidden = true;
    mail = null;
  } catch (err) {
    $("mail-error").textContent = err.message;
    $("mail-error").hidden = false;
    $("mail-send").disabled = false;
  }
});

$("primary-bot").addEventListener("click", () => { setMobileChat(true); open(primary()?.id); });
$("back-btn").addEventListener("click", () => setMobileChat(false));

$("messages").addEventListener("click", (e) => {
  if (e.target.closest("#stop")) return void api("POST", `/api/bots/${activeId}/stop`).catch(() => {});
  const copy = e.target.closest('[data-act="copy"]');
  if (copy) {
    const m = messages[activeId]?.find((x) => x.id === +copy.closest(".msg-row").dataset.id);
    if (m) navigator.clipboard.writeText(m.text);
    return;
  }
  const file = e.target.closest("[data-file]");
  if (file) return openFile(file.dataset.bot, file.dataset.file);
  if (e.target.closest(".open-screen")) return void openScreen();
  if (e.target.closest(".mail-edit")) return openMail(+e.target.closest(".question").dataset.id);
  const opt = e.target.closest(".option");
  if (!opt) return;
  const card = opt.closest(".question");
  const m = messages[activeId]?.find((x) => x.id === +card.dataset.id);
  if (!m || m.question.picked != null) return;
  m.question.picked = +opt.dataset.k;
  render(true);
  sendText(m.question.options[m.question.picked], { messageId: m.id, option: m.question.picked }).then((ok) => { if (ok && m.question.routine && details.open) openDetails(); });
});

$("composer").addEventListener("submit", (e) => {
  e.preventDefault();
  const text = $("input").value.trim();
  const id = activeId, files = attached[id] ?? [];
  if (!text && !files.length) return void voice?.start(); // nothing typed: talk instead
  if (files.some((f) => !f.id && !f.error)) return alert("Still attaching. Try again in a moment.");
  $("input").value = "";
  attached[id] = [];
  renderAttached();
  sendText(text, undefined, files.filter((f) => f.id).map((f) => f.id)).then((ok) => {
    if (ok || $("input").value || activeId !== id) return;
    $("input").value = text; // it didn't go out: keep it
    attached[id] = [...files, ...attached[id]];
    renderAttached();
  });
});

// New Bot window
const COLORS = ["#f5f5f5", "#9a6b3f", "#e5484d", "#e8702e", "#e9a23b", "#4cc06a", "#4fb5a5", "#3b82f6", "#8b5cf6", "#e64a9c", "#7a7a7a"];
const HARNESS_NAMES = { claude: "Claude Code", codex: "Codex", pi: "Pi" };
const nb = { color: COLORS[0], shape: "waddle", harness: "claude" };
const pickOne = (a) => a[Math.floor(Math.random() * a.length)];

// Shape and color choices, for the New Bot window and the details panel.
function shapeButtons(current, color, size) {
  const group = (label, ids) => `<div class="nb-group">${label}</div><div class="nb-shapes">${ids.map((s) =>
    `<button type="button" class="nb-shape" data-shape="${s}" title="${esc(ANIMATED[s]?.name ?? cap(s))}">${avatar(color, s, size, s === current)}</button>`).join("")}</div>`;
  return group("Robots", Object.keys(SHAPES)) + group("Animated", Object.keys(ANIMATED));
}
const colorButtons = (current) => COLORS.map((c) =>
  `<button type="button" class="nb-color ${c === current ? "on" : ""}" data-color="${c}" style="background:${c}" title="${c}"></button>`).join("");

function renderNewBot() {
  $("nb-preview").innerHTML = botAvatar({ id: "new", ...nb }, "preview", 150);
  syncAvatars();
  $("nb-shapes").innerHTML = shapeButtons(nb.shape, nb.color, 54);
  $("nb-colors").innerHTML = colorButtons(nb.color);
  const list = harnesses.length ? harnesses : Object.keys(HARNESS_NAMES);
  $("nb-harness").innerHTML = list.map((h) =>
    `<option value="${h}" ${h === nb.harness ? "selected" : ""}>${HARNESS_NAMES[h] || h}</option>`).join("");
  $("nb-create").disabled = !$("nb-name").value.trim();
}

function openNewBot() {
  Object.assign(nb, { color: pickOne(COLORS), shape: pickOne([...Object.keys(SHAPES), ...Object.keys(ANIMATED)]), harness: defaultHarness });
  $("nb-name").value = "";
  $("nb-error").hidden = true;
  renderNewBot();
  $("nb").hidden = false;
  $("nb-name").focus();
}
const closeNewBot = () => { $("nb").hidden = true; $("nb-preview").innerHTML = ""; syncAvatars(); };

$("new-btn").addEventListener("click", openNewBot);
$("nb-close").addEventListener("click", closeNewBot);
$("nb-cancel").addEventListener("click", closeNewBot);
$("nb").addEventListener("mousedown", (e) => { if (e.target === $("nb")) closeNewBot(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("nb").hidden) closeNewBot(); });
$("nb-name").addEventListener("input", () => { $("nb-create").disabled = !$("nb-name").value.trim(); });
$("nb-form").addEventListener("click", (e) => {
  const t = e.target.closest("[data-shape], [data-color]");
  if (!t) return;
  if (t.dataset.shape) nb.shape = t.dataset.shape;
  if (t.dataset.color) nb.color = t.dataset.color;
  renderNewBot();
});
$("nb-harness").addEventListener("change", (e) => { nb.harness = e.target.value; });
$("nb-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const name = $("nb-name").value.trim();
  if (!name) return;
  $("nb-create").disabled = true;
  try {
    const b = await api("POST", "/api/bots", { name, color: nb.color, shape: nb.shape, harness: nb.harness });
    upsertBot(b);
    closeNewBot();
    setMobileChat(true);
    open(b.id);
  } catch (err) {
    $("nb-error").textContent = err.message;
    $("nb-error").hidden = false;
    $("nb-create").disabled = false;
  }
});

// Bot details: a right-hand panel, opened by clicking the name at the top of the chat.
const ICONS = {
  clock: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/></svg>',
  job: '<svg viewBox="0 0 24 24"><rect x="4" y="7" width="16" height="12" rx="2"/><path d="M9 7V5.5A1.5 1.5 0 0 1 10.5 4h3A1.5 1.5 0 0 1 15 5.5V7"/></svg>',
  chevron: '<svg viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg>',
  trash: '<svg viewBox="0 0 24 24"><path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"/></svg>',
};
const CHECK_IN = {
  name: "Daily check-in",
  cron: "3 8 * * *",
  instruction: `Look for one useful thing to tell or offer me. Use your memory, our recent chat, and connected apps like mail and calendar. Only read, change nothing.
Good reasons: something today needs preparing, someone is waiting for my answer, something I promised is due, or I keep asking for the same thing and a routine could do it.
Offer, don't start the work yet. Don't repeat earlier check-ins. This is only for things worth my time.`,
};
const details = { open: false, tab: "activity", routines: [] };

async function openDetails() {
  details.open = true;
  if (!$("screen").hidden) closeScreen(); // one right-hand panel at a time
  details.routines = [];
  details.loaded = false;
  renderDetails();
  try { details.routines = await api("GET", `/api/bots/${activeId}/routines`); details.loaded = true; } catch {}
  renderDetails();
}
function closeDetails() { details.open = false; renderDetails(); }

function renderDetails() {
  const el = $("details");
  const b = bot(activeId);
  el.hidden = !details.open || !b;
  if (el.hidden) { el.innerHTML = ""; syncAvatars(); return; }
  const toggle = (on, attrs) => `<button type="button" class="switch ${on ? "on" : ""}" ${attrs}><span></span></button>`;
  const routines = details.routines.length
    ? details.routines.map((r) => `<div class="d-item"><div class="d-text"><div>${esc(r.name)}</div><div class="d-sub">${r.webhook ? "When its webhook is called" : r.mail_from ? `When mail arrives from ${r.mail_from === "*" ? "anyone" : esc(r.mail_from)}${r.mail_subject ? `, about "${esc(r.mail_subject)}"` : ""}` : esc(cronText(r.cron))}${r.last_run_at ? ` · Last ran ${when(r.last_run_at)}` : ""}</div></div>
        ${r.webhook ? `<button type="button" class="d-mini" data-hook="${r.id}">Address</button>` : ""}
        <button type="button" class="d-mini" data-run="${r.id}" title="Run it now">Run</button>
        <button type="button" class="d-mini" data-unroutine="${r.id}" title="Delete this routine">Delete</button>
        ${toggle(r.enabled, `data-routine="${r.id}" title="${r.enabled ? "Pause" : "Resume"}"`)}</div>`).join("")
    : `<div class="d-item d-empty">No routines yet.</div>`;
  const activity = `
    <div class="d-section"><span>Suggested</span></div>
    <div class="d-card">
      ${b.primary && details.loaded && !details.routines.some((r) => r.name === CHECK_IN.name) ? `<button class="d-item d-link" id="d-checkin">${ICONS.clock}<span>Check in with me every day</span>${ICONS.chevron}</button>` : ""}
      <button class="d-item d-link" data-prefill="Set up a routine to ">${ICONS.clock}<span>Create a routine</span>${ICONS.chevron}</button>
      <button class="d-item d-link" data-prefill="Your job: ">${ICONS.job}<span>Give it a job</span>${ICONS.chevron}</button>
    </div>
    <div class="d-section"><span>Routines</span></div>
    <div class="d-card">${routines}</div>
    <div class="d-section"><span>Computer</span></div>
    <div class="d-card"><div class="d-item d-computer">
      <div class="d-text"><div>Bot's computer</div><div class="d-sub">${b.working ? esc(b.status || "Working") : "Asleep"}</div></div>
      <div class="d-screen ${b.working ? "awake" : ""}">${botAvatar(b, "computer", 40)}${b.working ? "" : "<i>z</i>"}</div>
    </div></div>`;
  const list = harnesses.length ? harnesses : Object.keys(HARNESS_NAMES);
  const settings = `
    <div class="d-section"><span>Avatar</span></div>
    <div class="d-card d-avatar">${shapeButtons(b.shape, b.color, 36)}<div class="nb-colors">${colorButtons(b.color)}</div></div>
    <div class="d-section"><span>Bot</span></div>
    <div class="d-card">
      <label class="d-item"><span class="d-text">Runs on</span>
        <select id="d-harness">${list.map((h) => `<option value="${h}" ${h === b.harness ? "selected" : ""}>${HARNESS_NAMES[h] || h}</option>`).join("")}</select></label>
      <label class="d-item"><span class="d-text">Ask before acting</span>
        <select id="d-approvals">${Object.entries({ auto: "Risky actions", strict: "Everything but reading", off: "Never" }).map(([v, l]) =>
          `<option value="${v}" ${v === b.approvals ? "selected" : ""}>${l}</option>`).join("")}</select></label>
      <div class="d-item"><span class="d-text">Hide from sidebar</span>${toggle(b.hidden, 'id="d-hide"')}</div>
    </div>
    ${b.primary ? "" : `<div class="d-card"><button class="d-item d-link d-danger" id="d-delete">${ICONS.trash}<span>Delete Bot</span></button></div>`}`;
  el.innerHTML = `
    <button class="d-close" id="d-close" title="Close"><svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
    <div class="d-hero">${botAvatar(b, "details", 120)}
      <input class="d-name" id="d-name" value="${esc(b.name)}" maxlength="60" title="Rename" spellcheck="false" /></div>
    <div class="d-tabs">
      <button data-tab="activity" class="${details.tab === "activity" ? "on" : ""}">Activity</button>
      <button data-tab="settings" class="${details.tab === "settings" ? "on" : ""}">Settings</button>
    </div>
    ${details.tab === "activity" ? activity : settings}`;
  syncAvatars();
}

async function patchBot(body) {
  try { upsertBot(await api("PATCH", `/api/bots/${activeId}`, body)); render(true); renderDetails(); }
  catch (err) { alert(err.message); }
}

$("bot-pill").addEventListener("click", () => (details.open ? closeDetails() : openDetails()));
$("details").addEventListener("click", async (e) => {
  const t = e.target.closest("button");
  if (!t) return;
  if (t.id === "d-close") return closeDetails();
  if (t.dataset.tab) { details.tab = t.dataset.tab; return renderDetails(); }
  if (t.dataset.prefill) { $("input").value = t.dataset.prefill; $("input").focus(); return; }
  if (t.dataset.shape) return patchBot({ shape: t.dataset.shape });
  if (t.dataset.color) return patchBot({ color: t.dataset.color });
  if (t.id === "d-hide") return patchBot({ hidden: !bot(activeId).hidden });
  if (t.dataset.run) return void api("POST", `/api/routines/${t.dataset.run}/run`).catch((err) => alert(err.message));
  if (t.id === "d-checkin") {
    if (!confirm("Every day at 8:03 your main Bot looks through what it can read, and writes only if something is worth your time. Each check uses your AI plan. Turn it on?")) return;
    try { await api("POST", `/api/bots/${activeId}/routines`, CHECK_IN); } catch (err) { alert(err.message); }
    return openDetails();
  }
  if (t.dataset.unroutine) {
    const r = details.routines.find((x) => x.id === t.dataset.unroutine);
    if (confirm(`Delete the routine "${r.name}"?`)) try { await api("DELETE", `/api/routines/${r.id}`); } catch (err) { alert(err.message); }
    return openDetails();
  }
  if (t.dataset.hook) {
    try {
      const h = await api("GET", `/api/routines/${t.dataset.hook}/hook`);
      prompt("Give the outside service this address and key. The key goes in an \"Authorization: Bearer\" header, or in GitHub's Secret field.", `${location.origin}${h.path}   Key: ${h.key}`);
    } catch (err) { alert(err.message); }
    return;
  }
  if (t.dataset.routine) {
    const r = details.routines.find((x) => x.id === t.dataset.routine);
    try { Object.assign(r, await api("PATCH", `/api/routines/${r.id}`, { enabled: !r.enabled })); } catch (err) { alert(err.message); }
    return renderDetails();
  }
  if (t.id === "d-delete") {
    const b = bot(activeId);
    if (confirm(`Delete ${b.name}? This erases its chat, memory, and routines. Files on the computer stay.`)) {
      try { await api("DELETE", `/api/bots/${b.id}`); closeDetails(); } catch (err) { alert(err.message); }
    }
  }
});
$("details").addEventListener("change", (e) => { 
  if (e.target.id === "d-harness") patchBot({ harness: e.target.value });
  if (e.target.id !== "d-approvals") return;
  if (e.target.value === "off" && !confirm("Let this Bot do anything without asking? That includes deleting files, publishing, and using your Vault.")) return renderDetails();
  patchBot({ approvals: e.target.value });
});
$("details").addEventListener("keydown", (e) => { if (e.target.id === "d-name" && e.key === "Enter") e.target.blur(); });
$("details").addEventListener("focusout", (e) => {
  if (e.target.id !== "d-name") return;
  const name = e.target.value.trim();
  if (name && name !== bot(activeId)?.name) patchBot({ name });
  else e.target.value = bot(activeId)?.name ?? "";
});
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && details.open && $("nb").hidden) closeDetails(); });

// Settings window: approval rules, Vault, apps, and skills. Shared by all Bots.
const settings = { tab: "device", rules: [], vault: { on: false, secrets: [] }, apps: [], skills: [], connections: {} };
const S_TABS = { device: "This device", approvals: "Approvals", vault: "Vault", apps: "Apps", connections: "Connections", skills: "Skills", backup: "Backup" };

// Notifications for this browser or phone.
const worker = "serviceWorker" in navigator ? navigator.serviceWorker.register("sw.js").catch(() => null) : Promise.resolve(null);
const subscription = async () => (await worker)?.pushManager?.getSubscription();
// Inside the iPhone app, Apple delivers notifications, and the app gives us this phone's address.
const iphone = window.webkit?.messageHandlers?.superbot;
async function apnsOn() {
  const device = await iphone.postMessage("push");
  await api("POST", "/api/push", device);
  localStorage.apns = device.apns;
  localStorage.apnsSandbox = device.sandbox;
}
if (iphone && localStorage.apns) apnsOn().catch(() => {}); // the address can change

async function pushState() {
  if (iphone) return !(await api("GET", "/api/push")).apns ? "noapns" : localStorage.apns ? "on" : "off";
  if (!window.isSecureContext) return "http";
  const standalone = navigator.standalone || matchMedia("(display-mode: standalone)").matches;
  if (!("PushManager" in window)) return /iPhone|iPad|Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1 && !standalone ? "install" : "none";
  if (Notification.permission === "denied") return "blocked";
  return (await subscription()) ? "on" : "off";
}
async function pushOn() {
  if (iphone) return apnsOn();
  if ((await Notification.requestPermission()) !== "granted") return;
  const { key } = await api("GET", "/api/push");
  await navigator.serviceWorker.ready;
  const sub = await (await worker).pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  await api("POST", "/api/push", { ...sub.toJSON(), origin: location.origin });
}
async function pushOff() {
  if (iphone) {
    if (localStorage.apns) await api("DELETE", "/api/push", { apns: localStorage.apns, sandbox: localStorage.apnsSandbox === "true" });
    return localStorage.removeItem("apns");
  }
  const sub = await subscription();
  if (!sub) return;
  await api("DELETE", "/api/push", { endpoint: sub.endpoint });
  await sub.unsubscribe();
}
// Tapping a notification opens that Bot.
window.openBot = (id) => ready.then(() => { if (bot(id)) { setMobileChat(true); open(id); } });
navigator.serviceWorker?.addEventListener("message", (e) => window.openBot(e.data.bot));

async function openSettings() {
  settings.push = await pushState();
  $("settings").hidden = false;
  try {
    [settings.rules, settings.vault, settings.apps, settings.skills, settings.connections, store.direct, settings.backup] =
      await Promise.all(["rules", "secrets", "apps", "skills", "connections", "directory", "backup"].map((p) => api("GET", `/api/${p}`)));
  } catch (err) { alert(err.message); }
  renderSettings();
}

function renderSettings() {
  $("s-tabs").innerHTML = Object.entries(S_TABS).map(([id, label]) => `<button data-tab="${id}" class="${settings.tab === id ? "on" : ""}">${label}</button>`).join("");
  const row = (title, note, path, extra = "") => `<div class="d-item"><div class="d-text"><div class="s-title">${esc(title)}</div>${note ? `<div class="d-sub">${esc(note)}</div>` : ""}</div>${extra}
    <button type="button" class="d-mini" data-remove="${esc(path)}" data-name="${esc(title)}">Remove</button></div>`;
  const card = (rows, empty) => `<div class="d-card">${rows.join("") || `<div class="d-item d-empty">${empty}</div>`}</div>`;
  const RULES = { ask: "Ask first", allow: "Always allow", exact: "Always allow, exactly this" };
  const { rules, vault, apps, skills, connections } = settings;
  const secretPick = (name, first) => `<select name="${name}" aria-label="${first}" required><option value="">${first}</option>${vault.secrets.map((s) => `<option>${esc(s.name)}</option>`).join("")}</select>`;
  $("s-body").innerHTML = {
    device: () => `<p>${{
      on: "This device gets a notification when a Bot finishes or needs you.",
      off: "Get a notification when a Bot finishes or needs you.",
      blocked: "Notifications are blocked. Allow them for SuperBot in your browser or phone settings, then come back.",
      install: "On an iPhone or iPad, open this page in Safari, tap Share, then Add to Home Screen. Open SuperBot from there to turn on notifications.",
      noapns: "Your server can't send notifications to the iPhone app yet. See docs/phone.md.",
      http: "Notifications need an https:// address. See docs/phone.md.",
      none: "This browser can't show notifications.",
    }[settings.push]}</p>
      <div class="s-form">${{ on: '<button type="button" class="nb-btn primary" id="push-test">Send a test</button><button type="button" class="nb-btn" id="push-off">Turn off</button>',
        off: '<button type="button" class="nb-btn primary" id="push-on">Turn on notifications</button>' }[settings.push] ?? ""}</div>
      <form class="s-form" method="post" action="/logout"><button class="nb-btn">Log out</button>${iphone ? '<button type="button" class="nb-btn" id="change-server">Change server</button>' : ""}</form>`,
    approvals: () => `<p>Bots ask before risky actions, like deleting, publishing, or sending data. Rules change that. <code>*</code> matches anything, and "Ask first" always wins.</p>
      ${card(rules.map((r) => row(r.pattern, RULES[r.kind], `/api/rules/${r.id}`)), "No rules yet.")}
      <form class="s-form" data-post="/api/rules"><select name="kind"><option value="ask">Ask first</option><option value="allow">Always allow</option></select>
        <input name="pattern" placeholder="git push*" maxlength="1000" required /><button class="nb-btn primary">Add</button></form>`,
    vault: () => vault.on ? `<p>Bots can use these without seeing them. You approve each use.</p>
      ${card(vault.secrets.map((s) => row(s.name, s.note, `/api/secrets/${s.name}`)), "No secrets yet.")}
      <form class="s-form" data-post="/api/secrets"><input name="name" placeholder="GITHUB_TOKEN" maxlength="60" required /><input name="value" type="password" placeholder="Value" autocomplete="new-password" required />
        <input name="note" placeholder="What it's for" maxlength="200" /><button class="nb-btn primary">Save</button></form>`
      : `<p>The Vault is off. Set <code>VAULT_KEY</code> on the server to a long random value and restart.</p>`,
    apps: () => `<div id="store"></div>
      <h3 class="s-head">Your own servers</h3><p>Connect an MCP server, and every Bot can use its tools. If it needs a sign-in, add it, then press Sign in. If it needs a token, save that in the Vault first. Bots never see either.</p>
      ${card(apps.filter((a) => !fromList(a)).map((a) => row(a.name, a.url + (a.secret ? ` · ${a.secret}` : a.signed_in ? " · Signed in" : ""), `/api/apps/${a.name}`,
        a.secret ? "" : `<button type="button" class="d-mini" data-login="${esc(a.name)}">${a.signed_in ? "Sign in again" : "Sign in"}</button>`)), "No apps yet.")}
      <form class="s-form" data-post="/api/apps"><input name="name" placeholder="notion" maxlength="40" required /><input name="url" type="url" placeholder="https://example.com/mcp" required />
        <select name="secret"><option value="">No token</option>${vault.secrets.map((s) => `<option>${esc(s.name)}</option>`).join("")}</select><button class="nb-btn primary">Connect</button></form>`,
    connections: () => !vault.on ? `<p>These need the Vault. Set <code>VAULT_KEY</code> on the server to a long random value and restart.</p>` : `
      <p><b>Slack.</b> Message a Bot from Slack. Save the two tokens in the Vault first. Steps: docs/connections.md.</p>
      ${connections.slack ? card([row(bot(connections.slack.bot)?.name ?? primary()?.name ?? "Bot", connections.slackStatus, "/api/connections/slack")])
        : `<form class="s-form" data-post="/api/connections/slack"><select name="bot" aria-label="Bot">${bots.map((b) => `<option value="${esc(b.id)}">${esc(b.name)}</option>`).join("")}</select>
        <input name="member" placeholder="Your member ID (U012AB3CD)" maxlength="30" required />${secretPick("bot_token", "Bot token (xoxb)")}${secretPick("app_token", "App token (xapp)")}<button class="nb-btn primary">Connect</button></form>`}
      <p><b>Email.</b> Lets a routine start when an email arrives. Save an app password in the Vault first. SuperBot only reads your inbox.</p>
      ${connections.mail ? card([row(connections.mail.user, connections.mailStatus, "/api/connections/mail")])
        : `<form class="s-form" data-post="/api/connections/mail"><input name="host" placeholder="imap.gmail.com" maxlength="200" autocapitalize="none" required /><input name="user" placeholder="you@example.com" maxlength="200" autocapitalize="none" required />
        ${secretPick("secret", "App password")}<button class="nb-btn primary">Connect</button></form>`}`,
    skills: () => `<p>Instructions every Bot can follow. To add one, get a task working once, then tell the Bot: "Save that as a skill."</p>
      ${card(skills.map((s) => row(s.name, s.about, `/api/skills/${encodeURIComponent(s.name)}`, `<button type="button" class="d-mini" data-skill="${esc(s.name)}">View</button>`)), "No skills yet.")}
      <pre class="s-skill" id="s-skill" hidden></pre>`,
    backup: () => {
      const b = settings.backup, last = b.at ? when(b.at) : null;
      return `<p>One file with your chats, Bots and their memory, files, routines, and settings. Keep it private: anyone who has it can read all that.</p>
      ${card([`<div class="d-item"><div class="d-text"><div class="s-title">${last ? `Last backup: ${esc(last)}` : "No backup yet"}</div></div></div>`])}
      <p>${b.daily ? "SuperBot also makes one every day on the server." : "Daily backups are off. To turn them on, see docs/backup.md."}</p>
      ${b.error ? `<p class="s-bad">The last daily backup failed: ${esc(b.error)}</p>` : ""}
      <div class="s-form"><button type="button" class="nb-btn primary" id="backup">Download a backup</button></div>
      <p>Save it somewhere other than your server. Keep a copy of your <code>VAULT_KEY</code> too: it isn't in the file, and without it your saved secrets can't be read. To restore, see docs/backup.md.</p>`;
    },
  }[settings.tab]();
  if (settings.tab === "apps") loadStore();
}

// Ready-made apps, through Composio.
const store = { on: false, vault: false, apps: [], direct: [], q: "", turn: 0 };
/** Apps the user added from the list, not by address. */
const fromList = (a) => !a.secret && store.direct.some((d) => d.slug === a.name && d.url === a.url);
const NEEDS = { key: "Asks for a key from that app", setup: "Needs your own developer app at Composio" };
async function loadStore() {
  if (!$("store").innerHTML) $("store").innerHTML = "<p>Loading your apps…</p>";
  try {
    settings.apps = await api("GET", "/api/apps");
    Object.assign(store, await api("GET", "/api/composio"));
  } catch (err) { store.error = err.message; }
  renderStore();
}
function renderStore() {
  const el = $("store");
  if (!el) return;
  if (!store.vault) return void (el.innerHTML = "<p>Connecting Gmail, Calendar, Notion, and many more needs the Vault. Set <code>VAULT_KEY</code> on the server to a long random value and restart.</p>");
  const direct = settings.apps.filter(fromList).map((a) => ({ ...store.direct.find((d) => d.slug === a.name), ok: a.signed_in, remove: `/api/apps/${a.name}`, connect: `/api/directory/${a.name}` }));
  const hub = store.apps.map((a) => ({ ...a, remove: `/api/composio/apps/${a.slug}`, connect: `/api/composio/apps/${a.slug}` }));
  const mine = [...direct, ...hub].sort((a, b) => a.name.localeCompare(b.name));
  el.innerHTML = `${store.error ? `<p>${esc(store.error)}.</p>` : ""}${mine.length ? `<div class="d-card">${mine.map((a) => appRow(a, a.ok ? "Connected" : "Needs a sign-in",
      (a.ok ? "" : `<button type="button" class="d-mini" data-connect="${esc(a.connect)}">Sign in</button>`) + `<button type="button" class="d-mini" data-disconnect="${esc(a.remove)}" data-name="${esc(a.name)}">Disconnect</button>`)).join("")}</div>` : "<p>Pick an app and sign in. Every Bot can use it then.</p>"}
    <div class="s-form"><input id="store-q" type="search" placeholder="Search apps" maxlength="60" aria-label="Search apps" value="${esc(store.q)}" /></div>
    <div id="store-list" class="d-card s-store"></div>
    ${store.on ? `<div class="s-form"><button type="button" class="d-mini" data-hub="off">Remove the Composio key</button></div>`
      : `<h3 class="s-head">Google, Microsoft, Slack, GitHub, and 1,000 more</h3>
    <p>These connect through <a href="https://dashboard.composio.dev" target="_blank" rel="noopener">Composio</a>, an outside service with a free plan. Make a project API key there and paste it here. Composio keeps these sign-ins, and what your Bots do in these apps goes through it.</p>
    <form class="s-form" id="hub-key"><input name="key" type="password" placeholder="Composio API key" maxlength="200" autocomplete="off" required /><button class="nb-btn primary">Turn on</button></form>`}`;
  findApps();
}
const appRow = (a, note, buttons) => `<div class="d-item">${/^https:/.test(a.logo) ? `<img class="s-logo" src="${esc(a.logo)}" alt="" loading="lazy" />` : `<span class="s-logo">${esc(a.name[0].toUpperCase())}</span>`}<div class="d-text"><div class="s-title">${esc(a.name)}</div><div class="d-sub s-about">${esc(note)}</div></div>${buttons}</div>`;
async function findApps() {
  const turn = ++store.turn, list = $("store-list");
  const q = store.q.toLowerCase();
  const direct = store.direct.filter((d) => !settings.apps.some((a) => a.name === d.slug) && `${d.slug} ${d.name} ${d.about}`.toLowerCase().includes(q))
    .map((d) => ({ ...d, connect: `/api/directory/${d.slug}` }));
  const show = (hub, note = "") => {
    if (turn !== store.turn || !list?.isConnected) return;
    const all = q ? [...direct, ...hub] : [...hub, ...direct];
    list.innerHTML = all.map((a) => appRow(a, NEEDS[a.needs] ?? a.about ?? "", `<button type="button" class="d-mini" data-connect="${esc(a.connect)}">Connect</button>`)).join("")
      + (note || !all.length ? `<div class="d-item d-empty">${esc(note || (store.on ? "Nothing new by that name." : "Not in this list. Composio below may have it."))}</div>` : "");
  };
  if (!store.on) return show([]);
  try {
    const found = await api("GET", `/api/composio/apps?q=${encodeURIComponent(store.q)}`);
    show(found.filter((a) => !store.apps.some((c) => c.slug === a.slug)).map((a) => ({ ...a, connect: `/api/composio/apps/${a.slug}` })));
  } catch (err) { show([], err.message); }
}
let storeTimer;
$("settings").addEventListener("input", (e) => {
  if (e.target.id !== "store-q") return;
  store.q = e.target.value.trim();
  clearTimeout(storeTimer);
  storeTimer = setTimeout(findApps, 300);
});
/** Opens the app list, searching for `q`. Used by links a Bot sends. */
function openStore(q) {
  store.q = q;
  settings.tab = "apps";
  openSettings();
}
document.addEventListener("click", (e) => {
  const link = e.target.closest?.('a[href^="/?app="]');
  if (!link) return;
  e.preventDefault();
  openStore(new URL(link.href).searchParams.get("app"));
});

function savedSettings(path, data) {
  const key = path.split("/")[2];
  settings[key === "secrets" ? "vault" : key] = data;
  renderSettings();
}
const closeSettings = () => { $("settings").hidden = true; $("s-body").innerHTML = ""; };
$("settings-btn").addEventListener("click", openSettings);
$("s-close").addEventListener("click", closeSettings);
$("settings").addEventListener("mousedown", (e) => { if (e.target === $("settings")) closeSettings(); });
$("settings").addEventListener("click", async (e) => {
  const t = e.target.closest("button");
  if (!t) return;
  if (t.dataset.tab) { settings.tab = t.dataset.tab; return renderSettings(); }
  try {
    if (t.id === "push-on" || t.id === "push-off") {
      t.disabled = true;
      await (t.id === "push-on" ? pushOn() : pushOff()).finally(() => { t.disabled = false; });
      settings.push = await pushState();
      return renderSettings();
    }
    if (t.id === "backup") return save("/api/backup/download");
    if (t.id === "change-server") { await pushOff().catch(() => {}); return void iphone.postMessage("server"); }
    if (t.id === "push-test" && !(await api("POST", "/api/push/test")).sent) alert("The push service didn't accept it. Turn notifications off and on again.");
    if (t.dataset.connect) {
      t.disabled = true;
      return void (location.href = (await api("POST", t.dataset.connect).finally(() => { t.disabled = false; })).url);
    }
    if (t.dataset.disconnect && confirm(`Disconnect ${t.dataset.name}? Your Bots can't use it then.`)) {
      await api("DELETE", t.dataset.disconnect);
      return loadStore();
    }
    if (t.dataset.hub && confirm("Remove the key? Your Bots lose these apps. The sign-ins stay at Composio.")) {
      Object.assign(store, await api("DELETE", "/api/composio"));
      return renderStore();
    }
    if (t.dataset.login) return void (location.href = (await api("POST", `/api/apps/${t.dataset.login}/login`)).url);
    if (t.dataset.skill) {
      $("s-skill").textContent = (await api("GET", `/api/skills/${encodeURIComponent(t.dataset.skill)}`)).text;
      $("s-skill").hidden = false;
    }
    if (t.dataset.remove && confirm(`Remove ${t.dataset.name}?`)) savedSettings(t.dataset.remove, await api("DELETE", t.dataset.remove));
  } catch (err) { alert(err.message); }
});
$("settings").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (e.target.id === "hub-key") {
    try { Object.assign(store, await api("POST", "/api/composio", Object.fromEntries(new FormData(e.target)))); renderStore(); } catch (err) { alert(err.message); }
    return;
  }
  const path = e.target.dataset.post;
  if (!path) { await pushOff().catch(() => {}); return void e.target.submit(); } // Log out
  try { savedSettings(path, await api("POST", path, Object.fromEntries(new FormData(e.target)))); } catch (err) { alert(err.message); }
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (!$("viewer").hidden) closeViewer(); else if (!$("settings").hidden) closeSettings();
});

// Dictation, in browsers that have it. The browser may send the audio to its maker's servers.
const Speech = window.SpeechRecognition || window.webkitSpeechRecognition;
if (Speech) {
  const mic = $("mic"), speech = new Speech();
  let before = "", on = false;
  speech.interimResults = true;
  speech.onresult = (e) => { $("input").value = before + [...e.results].map((r) => r[0].transcript).join(""); };
  speech.onend = () => { on = false; mic.classList.remove("on"); $("input").focus(); };
  speech.onerror = (e) => { if (e.error === "not-allowed") alert("Allow the microphone for this site first."); };
  mic.hidden = false;
  mic.addEventListener("click", () => {
    if (on) return speech.stop();
    before = $("input").value ? `${$("input").value.trimEnd()} ` : "";
    on = true;
    mic.classList.add("on");
    speech.start();
  });
}

// Hands-free: listens, sends, reads the answer aloud, and listens again. Never answers an
// approval card: those need a tap.
const voice = Speech && window.speechSynthesis ? (() => {
  let on = false, botId = null, mic = null, waiting = false, quiet = 0, wake = null;
  const show = (text) => { $("voice-state").textContent = text; };
  const readable = (text) => text
    .replace(/```[\s\S]*?(```|$)/g, " There's code in the chat. ")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/https?:\/\/\S+/g, "a link")
    .replace(/^\s*[-*#>]+\s*/gm, "").replace(/[*_`|]/g, "").trim();

  function listen() {
    if (!on || mic || waiting || speechSynthesis.speaking || speechSynthesis.pending) return;
    show("Listening…");
    let said = "";
    const m = mic = new Speech();
    m.lang = navigator.language;
    m.interimResults = true;
    m.onresult = (e) => { said = [...e.results].map((r) => r[0].transcript).join(""); show(said); };
    m.onerror = (e) => {
      if (e.error === "not-allowed" || e.error === "service-not-allowed") { stop(); alert("Allow the microphone for this site first."); }
    };
    m.onend = () => {
      if (mic !== m) return;
      mic = null;
      if (!on) return;
      said = said.trim();
      if (!said) return ++quiet >= 6 ? stop() : void setTimeout(listen, 300); // nobody is there
      quiet = 0;
      waiting = true;
      show("Thinking…");
      sendText(said).then((ok) => { if (!ok) { waiting = false; listen(); } });
    };
    m.start();
  }
  function speak(text) {
    // Sentence by sentence: some browsers cut long speech off.
    for (const part of readable(text).match(/[^.!?\n]+[.!?\n]*/g) ?? []) {
      if (!part.trim()) continue;
      const u = new SpeechSynthesisUtterance(part.trim());
      u.lang = navigator.language;
      u.onstart = () => show("Speaking. Tap to interrupt.");
      u.onend = u.onerror = () => setTimeout(next, 100);
      speechSynthesis.speak(u);
    }
  }
  function next() {
    if (!on || speechSynthesis.speaking || speechSynthesis.pending) return;
    if (waiting) show("Thinking…"); else listen();
  }
  function hush() { const m = mic; mic = null; m?.abort(); speechSynthesis.cancel(); }
  function stop() {
    on = false;
    hush();
    wake?.release().catch(() => {});
    wake = null;
    $("voice-bar").hidden = true;
  }
  $("voice-end").addEventListener("click", stop);
  $("voice-state").addEventListener("click", () => { speechSynthesis.cancel(); setTimeout(next, 200); });
  return {
    start() {
      if (on || !bot(activeId)) return;
      [on, botId, waiting, quiet] = [true, activeId, false, 0];
      speechSynthesis.cancel();
      speechSynthesis.speak(new SpeechSynthesisUtterance("")); // iPhones only allow speech that starts with a tap
      navigator.wakeLock?.request("screen").then((w) => { if (on) wake = w; else w.release(); }).catch(() => {});
      $("voice-bar").hidden = false;
      setTimeout(listen, 150);
    },
    stop,
    check() { if (on && activeId !== botId) stop(); }, // another chat was opened
    heard(m) {
      if (!on || m.botId !== botId || m.role !== "bot") return;
      const m2 = mic; mic = null; m2?.abort(); // don't listen to ourselves
      const q = m.question;
      speak([m.text, q?.approval ? "I need your OK. Please look at the screen." : q ? `${q.title} ${q.options.join(", or ")}?` : ""].join("\n"));
      setTimeout(next, 200);
    },
    idle(id) { if (on && id === botId) { waiting = false; setTimeout(next, 200); } },
  };
})() : null;

$("hidden-btn").addEventListener("click", () => { showHidden = !showHidden; renderSidebar(); });
$("search-btn").addEventListener("click", () => {
  const s = $("search");
  s.hidden = !s.hidden;
  if (!s.hidden) s.focus(); else { filter = ""; found = []; s.value = ""; renderSidebar(); }
});
let searching;
$("search").addEventListener("input", (e) => {
  filter = e.target.value;
  clearTimeout(searching);
  if (filter.trim().length < 2) found = [];
  else searching = setTimeout(async () => {
    const q = filter;
    const list = await api("GET", `/api/search?q=${encodeURIComponent(q)}`).catch(() => []);
    if (q === filter) { found = list; renderSidebar(); }
  }, 200);
  renderSidebar();
});
$("messages").addEventListener("scroll", () => {
  updateScrollBtn();
  const el = $("messages");
  if (el.scrollTop < 300) page("before");
  if (el.scrollHeight - el.scrollTop - el.clientHeight < 300) page("after");
});
// Pictures make the chat longer once they load.
$("messages").addEventListener("load", () => {
  const el = $("messages");
  if (!past[activeId] && el.scrollHeight - el.scrollTop - el.clientHeight < 350) scrollToBottom();
}, true);
$("scroll-down").addEventListener("click", () => past[activeId] ? latest().catch((err) => alert(err.message)) : $("messages").scrollTo({ top: $("messages").scrollHeight, behavior: "smooth" }));
window.addEventListener("focus", () => { markRead(); renderSidebar(); });

const linked = new URLSearchParams(location.search).get("bot"); // opened from a notification
if (linked) { activeId = linked; setMobileChat(true); }
const wanted = new URLSearchParams(location.search).get("app"); // an app list link
if (location.search) history.replaceState(null, "", "/");
const ready = load();
if (wanted !== null) ready.then(() => openStore(wanted));
ready.then(connect).catch((err) => { $("messages").innerHTML = `<div class="timestamp">Can't reach the server: ${esc(err.message)}</div>`; });
