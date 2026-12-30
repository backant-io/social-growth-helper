const PEOPLE = [
  ["maker_ana", "Ana Maker", 4200],
  ["rust_ben", "Ben Rust", 18500],
  ["cleo_ships", "Cleo Ships", 950],
  ["dev_dario", "Dario Dev", 73000],
  ["eva_data", "Eva Data", 12400],
  ["finn_design", "Finn Design", 3100],
];

const IDEAS = [
  "Small teams win when they delete more code than they write. What did you delete this week?",
  "I rewrote our build in one evening and the tests now run in 40 seconds. Ask me how.",
  "Unpopular opinion: a good changelog brings more users than a launch video.",
  "Which local tool do you use each day and never talk about?",
  "We asked 200 founders what slowed them down. The answer was not money.",
  "Your first ten users do not want features. They want an answer in five minutes.",
  "SQLite is enough for longer than you think. Here is what we measured.",
  "Three questions I ask before I add a dependency to a product.",
];

const MINUTE = 60_000;

export const ME = { id: "7001", handle: "tester_one", name: "Test Person", followers: 1204, verified_followers: 117, following: 310 };

export function seed(now = Date.now()) {
  let last = 1_900_000_000_000_000_000n;
  const nextId = () => String((last += 1_000_003n));
  const people = new Map([[ME.handle, ME]]);
  PEOPLE.forEach(([handle, name, followers], i) => people.set(handle, { id: String(8001 + i), handle, name, followers, verified_followers: Math.round(followers / 9), following: 100 + i }));
  const posts = [];
  const add = (handle, text, minutes, metrics, more = {}) => {
    const [replies, reposts, likes, bookmarks, views] = metrics;
    const post = { id: nextId(), handle, text, at: now - minutes * MINUTE, lang: "en", media: [], reply_to: null, quote: null, promoted: false, metrics: { replies, reposts, likes, bookmarks, views }, mine: {}, ...more };
    posts.push(post);
    return post;
  };
  const own = add(ME.handle, "I log every reply that I write for 30 days. Day 1.", 60 * 26, [2, 1, 14, 3, 1840]);
  for (let i = 0; i < 40; i++) {
    const [handle, , followers] = PEOPLE[i % PEOPLE.length];
    const strength = 1 + ((i * 7) % 11);
    const views = Math.round(followers * strength * 0.9) + 137;
    add(handle, `${IDEAS[i % IDEAS.length]} (${i + 1})`, 8 + i * 3, [strength * 3, strength * 5, strength * 61, strength * 9, views], i % 9 === 4 ? { media: ["photo-1"] } : {});
  }
  add("cleo_ships", "Buy the best keyboard of the year today.", 20, [0, 0, 1, 0, 90], { promoted: true });
  add("eva_data", "Day 1 of 30 is the hard one. What do you track in the log?", 45, [0, 0, 3, 0, 210], { reply_to: own.id });
  add("finn_design", `@${ME.handle} how do you choose which post to answer first?`, 30, [0, 0, 1, 0, 75]);
  const dms = [{ with: "cleo_ships", from: "cleo_ships", text: "Hi, can you send me the checklist that you wrote about?", at: now - 50 * MINUTE }];
  return { people, posts, dms, nextId };
}
