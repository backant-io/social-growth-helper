import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import https from "node:https";
import { stripTypeScriptTypes } from "node:module";
import { setTimeout as pause } from "node:timers/promises";
import { ME, seed } from "./seed.mjs";

const LOGIN = "/i/flow/login";
const PAGE_SIZE = 8;
const LATENCY_MS = 120;
const SENDING_MS = 250;
const PIXEL = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==", "base64");
const clientScript = readFileSync(new URL("./page.js", import.meta.url));
const sharedRule = (name) => readFileSync(new URL(`../src/lib/${name}`, import.meta.url), "utf8");
const lengthScript = stripTypeScriptTypes(sharedRule("postLength.ts")).replace(/^import rules .*$/m, () => `const rules = ${sharedRule("postLength.rules.json")};`);
const badWorker = `
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(Promise.all([self.clients.claim(), fetch("/__test/bad-worker", { method: "POST", body: "{}" })])));
self.addEventListener("fetch", (e) => {
  if (e.request.mode !== "navigate") return;
  e.waitUntil(fetch("/__test/bad-answer", { method: "POST", body: "{}" }));
  e.respondWith(new Response("x", { status: 503, headers: { "content-type": "application/octet-stream" } }));
});`;

const world = {
  ...seed(),
  session: randomUUID(),
  lang: "en",
  clicks: [],
  bad_answers: 0,
  bad_workers: 0,
  uploads: [],
  following: new Set(["maker_ana"]),
  opened: {},
  eyes: {},
  faults: { invalid_response: 0, slow_ms: 0, hold: false, selectors: false, confirm: "normal", refuse: "", bad_worker: false },
};

const visible = () => world.posts.filter((p) => !(p.unconfirmed && world.faults.confirm !== "normal"));
const byId = (id) => visible().find((p) => p.id === id);
const newest = (a, b) => b.at - a.at;

function card(post) {
  const author = world.people.get(post.handle);
  const quoted = post.quote && byId(post.quote);
  const parent = post.reply_to && byId(post.reply_to);
  return { ...post, name: author.name, verified: author.followers > 10_000, following: world.following.has(post.handle), replying_to: parent?.handle ?? null, quoted: quoted ? { id: quoted.id, handle: quoted.handle, name: world.people.get(quoted.handle).name, text: quoted.text, media: quoted.media } : null };
}

function feed(posts, cursor) {
  const from = Number(cursor) || 0;
  const more = from + PAGE_SIZE < posts.length;
  return { posts: posts.slice(from, from + PAGE_SIZE).map(card), next: more ? from + PAGE_SIZE : null };
}

function thread(id) {
  const post = byId(id);
  if (!post) return { view: "gone" };
  const above = [];
  for (let p = byId(post.reply_to); p; p = byId(p.reply_to)) above.unshift(card(p));
  const replies = visible().filter((p) => p.reply_to === id).sort(newest);
  return { view: "post", above, post: card(post), replies: replies.map(card) };
}

function conversation(person) {
  return { view: "conversation", person, messages: world.dms.filter((m) => m.with === person.handle) };
}

const personById = (id) => [...world.people.values()].find((p) => p.id === id);

async function look({ url: address }) {
  await pause(LATENCY_MS + world.faults.slow_ms);
  const url = new URL(address, "https://x.com");
  const path = url.pathname.replace(/\/$/, "");
  const cursor = url.searchParams.get("cursor");
  const top = visible().filter((p) => !p.reply_to && p.handle !== ME.handle);
  const parts = path.split("/").filter(Boolean);
  if (path === "/home") return { view: "home", ...feed(url.searchParams.get("tab") === "following" ? top.filter((p) => world.following.has(p.handle)) : top, cursor) };
  if (path === "/compose/post") return { view: "home", compose: true, reply_to: null, ...feed(top, cursor) };
  if (path === "/intent/post") return { view: "home", compose: true, reply_to: url.searchParams.get("in_reply_to"), text: url.searchParams.get("text") ?? "", ...feed(top, cursor) };
  if (path === "/search") {
    const words = (url.searchParams.get("q") ?? "").toLowerCase().split(/\s+/).filter((w) => w && !w.includes(":"));
    const hits = top.filter((p) => words.every((w) => w.startsWith("from") || p.text.toLowerCase().includes(w)));
    return { view: "search", ...feed(url.searchParams.get("f") === "live" ? hits.sort(newest) : hits, cursor) };
  }
  if (path === "/notifications/mentions" || path === "/notifications") {
    const mine = new Set(visible().filter((p) => p.handle === ME.handle).map((p) => p.id));
    const forMe = visible().filter((p) => p.handle !== ME.handle && (mine.has(p.reply_to) || p.text.includes(`@${ME.handle}`)));
    return { view: "mentions", ...feed(forMe.sort(newest), cursor) };
  }
  if (path === "/i/account_analytics" || path === "/i/account_analytics/content") return { view: "account", days: Number(url.searchParams.get("days")) || 7, followers: ME.followers, verified: ME.verified_followers };
  if (path === "/messages") return { view: "messages", people: [...new Set(world.dms.map((m) => m.with))].map((h) => world.people.get(h)) };
  if (path === "/messages/compose") {
    const person = personById(url.searchParams.get("recipient_id"));
    return person ? conversation(person) : { view: "gone" };
  }
  if (parts[0] === "messages") {
    const person = parts[1].split("-").map(personById).find((p) => p && p !== ME);
    return person ? conversation(person) : { view: "gone" };
  }
  if (parts[1] === "status" && parts[3] === "analytics") {
    const post = byId(parts[2]);
    return post ? { view: "activity", post: card(post) } : { view: "gone" };
  }
  if (parts[1] === "status") return thread(parts[2]);
  const person = world.people.get(parts[0]);
  if (!person) return { view: "gone" };
  const theirs = visible().filter((p) => p.handle === person.handle && (parts[1] === "with_replies" || !p.reply_to)).sort(newest);
  const withPostAbove = theirs.flatMap((p) => [byId(p.reply_to), p].filter(Boolean));
  return { view: "profile", person, following: world.following.has(person.handle), ...feed([...new Set(withPostAbove)], cursor) };
}

async function create({ text, reply_to, quote, media }) {
  await pause(SENDING_MS);
  while (world.faults.hold) await pause(20);
  if (world.faults.refuse && text.includes(world.faults.refuse)) return { refused: true };
  const unconfirmed = world.faults.confirm !== "normal";
  const post = { id: world.nextId(), handle: ME.handle, text, at: Date.now(), lang: world.lang, media, reply_to, quote, promoted: false, metrics: { replies: 0, reposts: 0, likes: 0, bookmarks: 0, views: 1 }, mine: {}, by_test: true, unconfirmed };
  world.posts.push(post);
  return { id: post.id, handle: ME.handle, confirm: world.faults.confirm };
}

async function message({ to, text }) {
  await pause(SENDING_MS);
  world.dms.push({ with: to, from: ME.handle, text, at: Date.now(), by_test: true });
  return {};
}

const COUNT_OF = { like: "likes", repost: "reposts", bookmark: "bookmarks" };

function act({ id, what, on }) {
  const post = byId(id);
  if (what === "follow") {
    if (on) world.following.add(id);
    else world.following.delete(id);
    return {};
  }
  if (Boolean(post.mine[what]) !== on) post.metrics[COUNT_OF[what]] += on ? 1 : -1;
  post.mine[what] = on;
  return card(post);
}

function activity(id) {
  const { metrics } = byId(id);
  const grid = { Impressions: metrics.views, Engagements: metrics.likes + metrics.replies + metrics.reposts, DetailExpands: 12, ProfileVisits: 9, LinkClicks: 4, Likes: metrics.likes, Replies: metrics.replies, Reposts: metrics.reposts, Bookmarks: metrics.bookmarks };
  return { data: { tweet_result_by_rest_id: { result: { rest_id: id, grid_metrics: Object.entries(grid).map(([metric_type, metric_value]) => ({ metric_type, metric_value })) } } } };
}

function change(patch) {
  Object.assign(world.faults, patch.faults);
  if (patch.lang) world.lang = patch.lang;
  if (patch.end_session) world.session = randomUUID();
  if (patch.empty) world.posts = [];
  if (patch.following) world.following = new Set(patch.following);
  for (const p of patch.posts ?? []) world.posts.unshift({ id: world.nextId(), lang: world.lang, media: [], reply_to: null, quote: null, promoted: false, mine: {}, at: Date.now() - 10 * 60_000, metrics: { replies: 0, reposts: 0, likes: 0, bookmarks: 0, views: 0 }, ...p });
  return report();
}

const report = () => ({ me: ME, lang: world.lang, faults: world.faults, clicks: world.clicks.toSorted((a, b) => a.at - b.at), bad_answers: world.bad_answers, bad_workers: world.bad_workers, sent: world.posts.filter((p) => p.by_test), dms: world.dms.filter((m) => m.by_test), uploads: world.uploads, following: [...world.following], opened: world.opened, eyes: world.eyes, posts: world.posts.map(card) });

const ACTIONS = {
  "/i/api/view": look,
  "/i/api/create": create,
  "/i/api/act": act,
  "/i/api/dm": message,
  "/__test/bad-answer": () => ((world.bad_answers += 1), {}),
  "/__test/bad-worker": () => ((world.bad_workers += 1), {}),
  "/__test/click": (click) => (world.clicks.push(click), {}),
  "/__test/eyes": (eyes) => ((world.eyes[eyes.path] = eyes), {}),
  "/__test/set": change,
};

async function body(req) {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  return Buffer.concat(chunks);
}

function shell() {
  const first = JSON.stringify({ lang: world.lang, me: ME, faults: world.faults });
  return `<!doctype html><html lang="${world.lang}"><head><meta charset="utf-8"><title>X</title><link rel="stylesheet" href="/page.css"></head><body><div id="react-root"></div><div id="layers"></div><script>window.world=${first}</script><script type="module" src="/page.js"></script></body></html>`;
}

async function answer(req, res) {
  const url = new URL(req.url, `https://${req.headers.host}`);
  const send = (status, type, data, more = {}) => res.writeHead(status, { "content-type": type, "cache-control": "no-store", ...more }).end(data);
  const json = (value) => send(200, "application/json", JSON.stringify(value));
  if (url.hostname.endsWith("twimg.com")) return send(200, "image/png", PIXEL, { "access-control-allow-origin": "*" });
  if (url.pathname === "/page.js") return send(200, "text/javascript", clientScript);
  if (url.pathname === "/postLength.js") return send(200, "text/javascript", lengthScript);
  if (url.pathname === "/page.css") return send(200, "text/css", readFileSync(new URL("./page.css", import.meta.url)));
  if (url.pathname === "/sw.js") return send(200, "text/javascript", badWorker);
  if (url.pathname === "/favicon.ico") return send(200, "image/png", PIXEL);
  if (url.pathname === "/__test/state") return json(report());
  if (url.pathname.endsWith("/TweetActivityQuery")) return json(activity(url.searchParams.get("id")));
  if (url.pathname === "/i/media/upload") {
    const bytes = await body(req);
    await pause(SENDING_MS);
    world.uploads.push({ name: url.searchParams.get("name"), bytes: bytes.length });
    return json({ id: `upload-${world.uploads.length}` });
  }
  if (url.pathname === "/i/api/login") return send(200, "application/json", "{}", { "set-cookie": ["auth_token", "ct0"].map((name) => `${name}=${world.session}; Domain=x.com; Path=/; Secure; HttpOnly; SameSite=None; Max-Age=86400`) });
  if (req.method === "POST" && ACTIONS[url.pathname]) return json(await ACTIONS[url.pathname](JSON.parse((await body(req)).toString())));

  world.opened[url.pathname] = (world.opened[url.pathname] ?? 0) + 1;
  if (world.faults.invalid_response > 0) {
    world.faults.invalid_response -= 1;
    world.bad_answers += 1;
    return send(503, "application/octet-stream", "x");
  }
  const loggedIn = (req.headers.cookie ?? "").includes(`auth_token=${world.session}`);
  if (!loggedIn && url.pathname !== LOGIN) return send(302, "text/plain", "", { location: LOGIN });
  if (url.pathname === "/") return send(302, "text/plain", "", { location: "/home" });
  return send(200, "text/html; charset=utf-8", shell());
}

const pem = execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "-", "-out", "-", "-subj", "/CN=x.com", "-days", "2"], { stdio: ["ignore", "pipe", "ignore"] });
const server = https.createServer({ key: pem, cert: pem }, (req, res) => {
  answer(req, res).catch((error) => {
    console.error(error);
    res.writeHead(500, { "content-type": "text/plain" }).end(String(error));
  });
});
server.listen(Number(process.argv[2]) || 0, "127.0.0.1", () => console.log(server.address().port));
process.stdin.on("end", () => process.exit(0)).resume();
