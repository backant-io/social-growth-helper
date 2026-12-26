const LINK_LENGTH = 23;
const EMOJI_LENGTH = 2;
const LINK_CHARACTER = String.raw`[a-z0-9!*'();:=+,.$/%#\[\]\-_~@&?|\u{c0}-\u{24f}\u{400}-\u{4ff}]`;
const LINK_END = String.raw`[a-z0-9=_#/+\-&\u{c0}-\u{24f}\u{400}-\u{4ff}]`;
const DOMAIN_ENDS =
  "com|org|net|edu|gov|info|biz|io|ai|app|dev|co|me|xyz|tech|shop|blog|site|online|store|cloud|news|page|link|tv|gg|fm|ly|to|us|uk|ca|au|de|at|ch|fr|es|it|nl|be|eu|se|no|dk|fi|pl|pt|ie|br|mx|in|jp|kr|cn|ru|ua|tr";
const LINK = new RegExp(String.raw`(?:https?://${LINK_CHARACTER}*${LINK_END}|(?:[a-z0-9](?:[a-z0-9\-]*[a-z0-9])?\.)+(?:${DOMAIN_ENDS})(?:/(?:${LINK_CHARACTER}*${LINK_END})?)?)($|[^a-z0-9\-])`, "giu");
const EMOJI_STYLE = String.raw`(?:\p{Emoji_Modifier}|\u{fe0f}|[\u{e0020}-\u{e007f}]+)`;
const JOINED_EMOJI = String.raw`\u{200d}\p{Extended_Pictographic}${EMOJI_STYLE}?`;
const EMOJI_WITH_PARTS = new RegExp(String.raw`\p{Regional_Indicator}\p{Regional_Indicator}|[0-9#*]\u{fe0f}?\u{20e3}|\p{Extended_Pictographic}(?:${EMOJI_STYLE}(?:${JOINED_EMOJI})*|(?:${JOINED_EMOJI})+)`, "gu");
const LIGHT_CHARACTER = /[\u{0}-\u{10ff}\u{2000}-\u{200d}\u{2010}-\u{201f}\u{2032}-\u{2037}]/u;

const countOf = (text: string, pattern: RegExp) => text.match(pattern)?.length ?? 0;

export function postLength(text: string): number {
  const all = text.trim().normalize("NFC");
  const words = all.replace(LINK, "$1");
  const characters = [...words.replace(EMOJI_WITH_PARTS, "")];
  const light = characters.filter((character) => LIGHT_CHARACTER.test(character)).length;
  return countOf(all, LINK) * LINK_LENGTH + countOf(words, EMOJI_WITH_PARTS) * EMOJI_LENGTH + characters.length * 2 - light;
}
