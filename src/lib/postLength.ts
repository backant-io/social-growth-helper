import rules from "./postLength.rules.json";

const read = (rule: string, flags: string) => new RegExp(
  rules.names.reduce((pattern, [name, meaning]) => pattern.replaceAll(name, () => meaning), rule),
  flags,
);
const LINK = read(rules.link, "giu");
const PLAIN_DOMAIN = read(rules.plainDomain, "giu");
const EMOJI = read(rules.emoji, "gu");
const LIGHT_CHARACTER = read(rules.light, "gu");

interface Link {
  start: number;
  end: number;
}

function findFrom(pattern: RegExp, text: string, start: number) {
  pattern.lastIndex = start;
  return pattern.exec(text);
}

function findPlainDomains(domain: string): Link[] {
  const found: Link[] = [];
  let end = 0;
  for (let match = findFrom(PLAIN_DOMAIN, domain, end); match; match = findFrom(PLAIN_DOMAIN, domain, end)) {
    end = match.index + match[1].length;
    found.push({ start: match.index, end });
  }
  return found;
}

function findLinks(text: string): Link[] {
  if (!text.includes(".")) return [];
  const links: Link[] = [];
  let end = 0;
  for (let match = findFrom(LINK, text, end); match; match = findFrom(LINK, text, end)) {
    const [, before, protocol = "", domain, path = "", rest = ""] = match;
    const start = match.index + before.length;
    const domainStart = start + protocol.length;
    end = domainStart + domain.length + path.length + rest.length;
    if (protocol) links.push({ start, end });
    else if (!/[-_./]/.test(before)) {
      const plain = findPlainDomains(domain).map((link) => ({ start: domainStart + link.start, end: domainStart + link.end }));
      links.push(...plain.map((link, index) => (path && index === plain.length - 1 ? { ...link, end } : link)));
    }
  }
  return links;
}

const countOf = (text: string, pattern: RegExp) => text.match(pattern)?.length ?? 0;

function wordsLength(text: string): number {
  const characters = text.replace(EMOJI, "");
  return countOf(text, EMOJI) * rules.emojiLength + [...characters].length * 2 - countOf(characters, LIGHT_CHARACTER);
}

export function postLength(text: string): number {
  const all = text.trim().normalize("NFC");
  const links = findLinks(all);
  const words = [...links.map(({ start }, index) => all.slice(links[index - 1]?.end ?? 0, start)), all.slice(links.at(-1)?.end ?? 0)];
  return links.length * rules.linkLength + words.reduce((length, part) => length + wordsLength(part), 0);
}
