import { postLength } from "/postLength.js";

const { lang, me, faults } = window.world;
const NUMBER = new Intl.NumberFormat(lang);
const SHORT = new Intl.NumberFormat(lang, { notation: "compact", maximumFractionDigits: 1 });
const W = {
  en: {
    forYou: "For you", following: "Following", followers: "Followers", verified: "Verified Followers", search: "Search", mentions: "Mentions", messages: "Messages", profile: "Profile",
    hint: "What is happening?", replyHint: "Post your reply", post: "Post", reply: "Reply", all: "Post all", add: "Add post", close: "Close", more: "More", replyingTo: "Replying to", ad: "Ad",
    like: "Like", unlike: "Liked", repost: "Repost", unrepost: "Undo repost", quote: "Quote", bookmark: "Bookmark", unbookmark: "Remove from Bookmarks",
    replies: "replies", reposts: "reposts", likes: "likes", bookmarks: "bookmarks", views: "views", analytics: "View post analytics",
    sent: "Your post was sent.", refused: "Something went wrong. Please try again.", view: "View", follow: "Follow", unfollow: "Following", stopFollowing: "Unfollow", login: "Log in", message: "Message", start: "Start a new message", send: "Send",
    gone: "Hmm...this page doesn’t exist. Try searching for something else.", none: "No results", impressions: "Impressions", rate: "Engagement rate", engagements: "Engagements", visits: "Profile visits", clicks: "Link clicks",
  },
  de: {
    forYou: "Für dich", following: "Folge ich", followers: "Follower", verified: "Verifizierte Follower", search: "Suchen", mentions: "Erwähnungen", messages: "Nachrichten", profile: "Profil",
    hint: "Was gibt’s Neues?", replyHint: "Poste deine Antwort", post: "Posten", reply: "Antworten", all: "Alle posten", add: "Post hinzufügen", close: "Schließen", more: "Mehr", replyingTo: "Antwort an", ad: "Anzeige",
    like: "Gefällt mir", unlike: "Gefällt mir nicht mehr", repost: "Reposten", unrepost: "Repost rückgängig machen", quote: "Zitieren", bookmark: "Lesezeichen setzen", unbookmark: "Aus Lesezeichen entfernen",
    replies: "Antworten", reposts: "Reposts", likes: "Gefällt mir", bookmarks: "Lesezeichen", views: "Aufrufe", analytics: "Post-Analytics anzeigen",
    sent: "Dein Post wurde gesendet.", refused: "Etwas ist schiefgelaufen. Bitte versuche es noch einmal.", view: "Ansehen", follow: "Folgen", unfollow: "Folge ich", stopFollowing: "Entfolgen", login: "Anmelden", message: "Nachricht", start: "Neue Nachricht verfassen", send: "Senden",
    gone: "Hmm ... diese Seite existiert nicht. Versuche, nach etwas anderem zu suchen.", none: "Keine Ergebnisse", impressions: "Impressions", rate: "Engagement-Rate", engagements: "Engagements", visits: "Profilbesuche", clicks: "Link-Klicks",
  },
}[lang];

const layers = document.getElementById("layers");
const root = document.getElementById("react-root");

function h(tag, attributes, ...children) {
  const el = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes ?? {})) {
    if (value === null || value === undefined || value === false) continue;
    if (name.startsWith("on")) el.addEventListener(name.slice(2), value);
    else if (name === "testid") el.dataset.testid = faults.selectors ? `new-${value}` : value;
    else el.setAttribute(name, value === true ? "" : value);
  }
  el.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
  return el;
}

async function call(path, value) {
  const answer = await fetch(path, value === undefined ? undefined : { method: "POST", body: JSON.stringify(value) });
  return answer.json();
}

const tell = (path, value) => navigator.sendBeacon(path, JSON.stringify(value));
const clicked = (what, more) => tell("/__test/click", { what, at: performance.timeOrigin + performance.now(), page: performance.timeOrigin, ...more });
addEventListener("pointerdown", (e) => clicked("pointer", { on: e.target.closest("[data-testid]")?.dataset.testid ?? e.target.localName }), true);

const load = (url) => call("/i/api/view", { url: String(url) });
const statusUrl = (p) => `/${p.handle}/status/${p.id}`;
const age = (at) => {
  const minutes = Math.max(0, Math.round((Date.now() - at) / 60_000));
  return minutes < 60 ? `${minutes}m` : minutes < 1440 ? `${Math.round(minutes / 60)}h` : `${Math.round(minutes / 1440)}d`;
};

function toast(created) {
  if (created.confirm === "none") return;
  const link = created.confirm === "normal" && h("a", { href: statusUrl(created) }, W.view);
  const el = h("div", { testid: "toast", role: "alert", class: "toast" }, h("span", {}, created.refused ? W.refused : W.sent), link ? " " : null, link);
  layers.append(el);
  setTimeout(() => el.remove(), 4000);
}

function toggle(post, what, words, icon, count) {
  const on = Boolean(post.mine[what]);
  const done = { like: "unlike", bookmark: "removeBookmark" }[what];
  return h("button", {
    testid: on ? done : what,
    "aria-label": `${NUMBER.format(count)} ${words[0]}. ${on ? words[2] : words[1]}`,
    onclick: async (e) => {
      const button = e.currentTarget;
      clicked(on ? done : what, { id: post.id });
      const next = await call("/i/api/act", { id: post.id, what, on: !on });
      button.closest("article").replaceWith(card(next));
    },
  }, `${icon} ${SHORT.format(count)}`);
}

function repostButton(post) {
  const on = Boolean(post.mine.repost);
  const choose = async (article) => {
    clicked(on ? "unretweetConfirm" : "retweetConfirm", { id: post.id });
    menu?.remove();
    article.replaceWith(card(await call("/i/api/act", { id: post.id, what: "repost", on: !on })));
  };
  let menu = null;
  return h("button", {
    testid: on ? "unretweet" : "retweet",
    "aria-label": `${NUMBER.format(post.metrics.reposts)} ${W.reposts}. ${on ? W.unrepost : W.repost}`,
    onclick: (e) => {
      const at = e.currentTarget.getBoundingClientRect();
      const article = e.currentTarget.closest("article");
      menu = h("div", { role: "menu", style: `left:${at.left}px;top:${at.top}px` },
        h("div", { role: "menuitem", tabindex: 0, testid: on ? "unretweetConfirm" : "retweetConfirm", onclick: () => choose(article) }, on ? W.unrepost : W.repost),
        h("a", { role: "menuitem", tabindex: 0, href: "/compose/post", onclick: (click) => { click.preventDefault(); menu.remove(); openDialog({ quote: post }); } }, W.quote));
      layers.append(menu);
    },
  }, `⟲ ${SHORT.format(post.metrics.reposts)}`);
}

const follow = (handle, on) => {
  clicked(on ? "follow" : "unfollow", { id: handle });
  return call("/i/api/act", { id: handle, what: "follow", on });
};

function askBeforeUnfollow(handle) {
  const layer = h("div", { class: "mask" });
  const confirm = h("button", { testid: "confirmationSheetConfirm", class: "send", onclick: async () => {
    layer.remove();
    sheet.remove();
    await follow(handle, false);
    await render();
  } }, W.stopFollowing);
  const sheet = h("div", { role: "dialog", testid: "confirmationSheetDialog" }, h("div", { class: "row" }, `${W.stopFollowing} @${handle}?`), confirm);
  layers.append(layer, sheet);
}

function authorMenu(post) {
  return h("button", { testid: "caret", "aria-label": W.more, onclick: (e) => {
    const at = e.currentTarget.getBoundingClientRect();
    const close = () => (layer.remove(), menu.remove());
    const layer = h("div", { class: "behind-menu", onclick: close });
    const choose = async () => {
      close();
      if (post.following) return askBeforeUnfollow(post.handle);
      await follow(post.handle, true);
      await render();
    };
    const menu = h("div", { role: "menu", style: `right:${innerWidth - at.right}px;top:${at.top}px` }, h("div", { role: "menuitem", tabindex: 0, onclick: choose }, `${post.following ? W.stopFollowing : W.follow} @${post.handle}`));
    layers.append(layer, menu);
  } }, "…");
}

function groupLabel({ metrics }) {
  return ["replies", "reposts", "likes", "bookmarks", "views"].filter((k) => metrics[k] > 0).map((k) => `${NUMBER.format(metrics[k])} ${W[k]}`).join(", ");
}

const pictures = (names) => names.map((name) => h("div", { testid: "tweetPhoto" }, h("img", { alt: "", src: `https://pbs.twimg.com/media/${name}?format=jpg&name=small` })));

function card(post) {
  const { metrics } = post;
  return h("article", { testid: "tweet", role: "article", tabindex: 0 },
    h("div", { testid: "Tweet-User-Avatar" }, h("a", { href: `/${post.handle}`, role: "link" }, h("img", { alt: "", src: `https://pbs.twimg.com/profile_images/${post.handle}/face_normal.png` }))),
    h("div", { testid: "User-Name" },
      h("a", { href: `/${post.handle}` }, h("span", {}, post.name)), post.verified && h("svg", { testid: "icon-verified", "aria-label": "Verified account" }),
      h("div", {}, h("a", { href: `/${post.handle}` }, `@${post.handle}`), " · ", h("a", { href: statusUrl(post) }, h("time", { datetime: new Date(post.at).toISOString() }, age(post.at))))),
    post.handle !== me.handle && authorMenu(post),
    post.replying_to && h("div", {}, `${W.replyingTo} `, h("a", { href: `/${post.replying_to}` }, `@${post.replying_to}`)),
    h("div", { testid: "tweetText", lang: post.lang, dir: "auto" }, post.text),
    pictures(post.media),
    post.quoted && h("div", { testid: "quoteTweet", role: "link", tabindex: 0, "data-kind": "quote" }, h("div", {}, `${post.quoted.name} @${post.quoted.handle}`), h("div", { testid: "tweetText", dir: "auto" }, post.quoted.text), pictures(post.quoted.media)),
    post.promoted && h("div", { testid: "placementTracking" }, W.ad),
    h("div", { role: "group", "aria-label": groupLabel(post) },
      h("button", { testid: "reply", "aria-label": `${NUMBER.format(metrics.replies)} ${W.replies}. ${W.reply}`, onclick: () => openDialog({ reply_to: post }) }, `↩ ${SHORT.format(metrics.replies)}`),
      repostButton(post),
      toggle(post, "like", [W.likes, W.like, W.unlike], "♡", metrics.likes),
      h("a", { href: `${statusUrl(post)}/analytics`, "aria-label": `${NUMBER.format(metrics.views)} ${W.views}. ${W.analytics}` }, `▥ ${SHORT.format(metrics.views)}`),
      toggle(post, "bookmark", [W.bookmarks, W.bookmark, W.unbookmark], "⚑", metrics.bookmarks)));
}

function composer({ reply_to = null, quote = null, inline = false, text = "", done }) {
  const parts = [];
  const media = [];
  let busy = 0;
  const attachments = h("div", {});
  const boxes = h("div", {});
  const ready = () => busy === 0 && parts.every((p) => p.innerText.trim() !== "" && postLength(p.innerText) <= 280);
  const update = () => {
    send.setAttribute("aria-disabled", String(!ready()));
    look();
  };
  const addBox = (start) => {
    const box = h("div", { testid: `tweetTextarea_${parts.length}`, role: "textbox", contenteditable: "true", "aria-label": W.post, "data-hint": reply_to ? W.replyHint : W.hint, oninput: update, onfocus: look, onblur: look }, start);
    parts.push(box);
    boxes.append(box);
    return box;
  };
  const attach = async (e) => {
    for (const file of e.target.files) {
      busy += 1;
      update();
      const { id } = await (await fetch(`/i/media/upload?name=${encodeURIComponent(file.name)}`, { method: "POST", body: file })).json();
      media.push(id);
      attachments.replaceChildren(h("div", { testid: "attachments" }, media.map(() => h("div", {}, h("img", { alt: "", src: "https://pbs.twimg.com/media/upload" })))));
      busy -= 1;
      update();
    }
  };
  const press = async () => {
    const texts = parts.map((p) => p.innerText.trim());
    clicked("send", { text: texts[0], enabled: ready() });
    if (!ready()) return;
    let parent = reply_to?.id ?? null;
    let first = null;
    for (const [i, part] of texts.entries()) {
      const created = await call("/i/api/create", { text: part, reply_to: parent, quote: i === 0 ? quote?.id ?? null : null, media: i === 0 ? media : [] });
      if (created.refused) return toast(created);
      first ??= created;
      parent = created.id;
    }
    for (const p of parts) p.textContent = "";
    await done(first);
    toast(first);
  };
  const send = h("button", { testid: inline ? "tweetButtonInline" : "tweetButton", class: "send", role: "button", "aria-disabled": "true", onclick: press }, reply_to ? W.reply : W.post);
  const add = !reply_to && !inline && h("button", { testid: "addButton", "aria-label": W.add, onclick: () => { addBox().focus(); send.textContent = W.all; update(); } }, "+");
  addBox(text);
  const el = h("div", { class: "composer", "data-composer": reply_to?.id ?? "" }, reply_to && h("div", {}, `${W.replyingTo} @${reply_to.handle}`), boxes, attachments, quote && h("div", { "data-kind": "quote" }, quote.text), h("input", { testid: "fileInput", type: "file", multiple: true, hidden: true, onchange: attach }), add, send);
  setTimeout(update);
  return el;
}

let leaveDialog = null;
function openDialog({ reply_to, quote, text }) {
  leaveDialog?.();
  const back = location.pathname === "/compose/post" || location.pathname === "/intent/post" ? "/home" : location.pathname;
  history.pushState(null, "", "/compose/post");
  const mask = h("div", { class: "mask", testid: "mask", onclick: () => leaveDialog?.() });
  const box = composer({ reply_to, quote, text, done: async () => { leaveDialog(); if (reply_to) await refresh(); } });
  const dialog = h("div", { role: "dialog", "aria-modal": "true" }, h("button", { testid: "app-bar-close", "aria-label": W.close, onclick: () => leaveDialog?.() }, "✕"), reply_to && h("div", { class: "row" }, reply_to.text), box);
  leaveDialog = () => {
    leaveDialog = null;
    mask.remove();
    dialog.remove();
    history.replaceState(null, "", back);
    look();
  };
  layers.append(mask, dialog);
  box.querySelector("[contenteditable]").focus();
}

async function refresh() {
  if (/\/status\/\d+$/.test(location.pathname)) await render();
}

function list(view) {
  const box = h("section", { role: "region" }, view.posts.map(card));
  let next = view.next;
  let loading = false;
  window.onscroll = async () => {
    if (loading || next === null || innerHeight + scrollY < document.documentElement.scrollHeight - 1200) return;
    loading = true;
    const url = new URL(location.href);
    url.searchParams.set("cursor", next);
    const more = await load(url);
    box.append(...more.posts.map(card));
    next = more.next;
    loading = false;
  };
  if (view.posts.length === 0) box.append(h("div", { testid: "emptyState" }, h("div", { testid: "empty_state_header_text" }, W.none)));
  return box;
}

function tab(name, selected, onclick) {
  return h("button", { role: "tab", "aria-selected": String(selected), onclick }, name);
}

const VIEWS = {
  home(view) {
    const box = h("div", {}, list(view));
    const pick = (following) => async (e) => {
      for (const t of e.currentTarget.parentElement.children) t.setAttribute("aria-selected", String(t === e.currentTarget));
      box.replaceChildren(list(await load(following ? "/home?tab=following" : "/home")));
    };
    if (view.compose) setTimeout(async () => openDialog({ text: view.text, reply_to: view.reply_to ? (await load(`/i/status/${view.reply_to}`)).post : undefined }));
    return [h("div", { role: "tablist" }, tab(W.forYou, true, pick(false)), tab(W.following, false, pick(true))), composer({ inline: true, done: refresh }), box];
  },
  search: (view) => [h("div", { role: "tablist" }, tab("Top", !location.search.includes("f=live")), tab("Latest", location.search.includes("f=live"))), list(view)],
  mentions: (view) => [h("header", {}, W.mentions), list(view)],
  gone: () => [h("div", { testid: "error-detail", class: "row" }, W.gone)],
  post: (view) => [view.above.map(card), card(view.post), composer({ reply_to: view.post, inline: true, done: refresh }), view.replies.map(card)],
  profile(view) {
    const { person, following } = view;
    const own = person.handle === me.handle;
    const button = h("button", { testid: `${person.id}-${following ? "unfollow" : "follow"}`, "aria-label": `${following ? W.unfollow : W.follow} @${person.handle}`, onclick: async () => {
      if (following) return askBeforeUnfollow(person.handle);
      await follow(person.handle, true);
      await render();
    } }, following ? W.unfollow : W.follow);
    return [h("header", {}, h("div", { testid: "UserName" }, `${person.name} @${person.handle}`),
      !own && button, !own && h("button", { testid: "sendDMFromProfile", "aria-label": W.message, onclick: () => location.assign(`/messages/${me.id}-${person.id}`) }, "✉"),
      h("div", {}, h("a", { href: `/${person.handle}/following` }, `${SHORT.format(person.following)} ${W.following}`)),
      own && h("div", {}, h("a", { href: `/${person.handle}/verified_followers` }, `${SHORT.format(person.verified_followers)} ${W.verified}`)),
      h("div", {}, h("a", { href: `/${person.handle}/followers` }, `${NUMBER.format(person.followers)} ${W.followers}`))), list(view)];
  },
  messages: (view) => [h("header", {}, W.messages), view.people.map((p) => h("div", { testid: "conversation", class: "row", onclick: () => location.assign(`/messages/${me.id}-${p.id}`) }, `${p.name} @${p.handle}`))],
  conversation(view) {
    const entries = h("div", { testid: "DmScrollerContainer" }, view.messages.map((m) => h("div", { testid: "messageEntry", class: "row", "data-from": m.from }, m.text)));
    const box = h("div", { testid: "dmComposerTextInput", role: "textbox", contenteditable: "true", "aria-label": W.start, "data-hint": W.start, oninput: () => send.setAttribute("aria-disabled", String(box.innerText.trim() === "")) });
    const send = h("button", { testid: "dmComposerSendButton", "aria-label": W.send, "aria-disabled": "true", onclick: async () => {
      const text = box.innerText.trim();
      clicked("dm", { text, enabled: text !== "" });
      if (text === "") return;
      await call("/i/api/dm", { to: view.person.handle, text });
      if (faults.confirm !== "none") entries.append(h("div", { testid: "messageEntry", class: "row", "data-from": me.handle }, text));
      box.textContent = "";
      send.setAttribute("aria-disabled", "true");
    } }, "➤");
    return [h("header", {}, h("a", { href: `/${view.person.handle}` }, `${view.person.name} @${view.person.handle}`)), entries, h("div", { class: "composer" }, box, send)];
  },
  async activity(view) {
    const { data } = await call(`/i/api/graphql/local/TweetActivityQuery?id=${view.post.id}`);
    const value = (type) => data.tweet_result_by_rest_id.result.grid_metrics.find((m) => m.metric_type === type).metric_value;
    const cards = [[W.impressions, "Impressions"], [W.engagements, "Engagements"], [W.visits, "ProfileVisits"], [W.clicks, "LinkClicks"]].map(([name, type]) => h("div", {}, h("div", {}, NUMBER.format(value(type))), h("div", {}, name)));
    return [h("header", {}, W.analytics), h("div", { class: "cards" }, cards)];
  },
  account(view) {
    const week = view.days === 7;
    const values = week ? { impressions: 18_400, rate: 4.2, engagements: 772, visits: 96, replies: 41, likes: 503 } : { impressions: 61_200, rate: 3.8, engagements: 2_325, visits: 310, replies: 144, likes: 1_610 };
    const box = (name, value) => h("div", {}, h("div", {}, name), h("div", {}, value), h("div", {}, "+12%"));
    const range = (name, days) => tab(name, view.days === days, async () => { const next = await load(`/i/account_analytics?days=${days}`); document.querySelector("main").replaceChildren(...VIEWS.account(next)); });
    return [h("div", { role: "tablist" }, range("7D", 7), range("2W", 14), range("4W", 28), range("3M", 90)),
      h("div", { class: "cards" }, h("div", {}, h("div", {}, W.verified), h("div", {}, `${NUMBER.format(view.verified)} / ${NUMBER.format(view.followers)}`)), box(W.impressions, SHORT.format(values.impressions)), box(W.rate, `${NUMBER.format(values.rate)}%`), box(W.engagements, NUMBER.format(values.engagements)), box(W.visits, NUMBER.format(values.visits)), box(W.replies.replace(/^./, (c) => c.toUpperCase()), NUMBER.format(values.replies)), box(W.likes.replace(/^./, (c) => c.toUpperCase()), NUMBER.format(values.likes)))];
  },
};

function frame(content) {
  const link = (href, name, testid) => h("a", { href, testid }, name);
  return [h("nav", { role: "navigation" }, link("/home", "X"), link("/search?q=", W.search), link("/notifications/mentions", W.mentions), link("/messages", W.messages, "AppTabBar_DirectMessage_Link"), link(`/${me.handle}`, W.profile, "AppTabBar_Profile_Link"),
    h("button", { testid: "SideNav_NewTweet_Button", class: "send", onclick: () => openDialog({}) }, W.post),
    h("button", { testid: "SideNav_AccountSwitcher_Button" }, h("div", {}, me.name), h("div", {}, `@${me.handle}`))), h("main", { role: "main" }, content.flat())];
}

const middle = (el) => {
  const r = el.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
};

function look() {
  const forms = [...document.querySelectorAll("[data-composer]")];
  const form = forms.find((f) => f.closest('[role="dialog"]')) ?? forms[0];
  const seen = form && { box: middle(form.querySelector("[contenteditable]")), text: [...form.querySelectorAll("[contenteditable]")].map((b) => b.innerText.trim()).join("\n"), focused: form.contains(document.activeElement), send: middle(form.querySelector(".send")) };
  tell("/__test/eyes", { path: root.dataset.path, seen: seen ?? null, texts: [...document.querySelectorAll("article [dir=auto]")].map((e) => e.innerText) });
}

async function render() {
  const view = await load(location.href);
  root.dataset.path = location.pathname;
  root.replaceChildren(...frame(await VIEWS[view.view](view)));
  look();
}

async function start() {
  if (faults.bad_worker) await navigator.serviceWorker.register("/sw.js");
  if (location.pathname !== "/i/flow/login") return render();
  const enter = async () => {
    await call("/i/api/login");
    location.assign("/home");
  };
  root.replaceChildren(h("main", {}, h("input", { name: "text", autocomplete: "username" }), h("button", { testid: "LoginForm_Login_Button", onclick: enter }, W.login)));
}

await start();
