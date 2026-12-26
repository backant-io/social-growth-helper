import { postLength } from "./postLength";

const PARAGRAPH_END = /\n\s*\n\s*$/;
const LINE_END = /\n\s*$/;
const SENTENCE_END = /[.!?…。！？]["'”’)\]]*\s*$/u;
const SMALLEST_SHARE = 0.25;

function piecesOf(text: string, maxChars: number): string[] {
  const words = text.match(/\S+\s*/gu) ?? [];
  const letters = new Intl.Segmenter(undefined, { granularity: "grapheme" });
  return words.flatMap((word) => (postLength(word) > maxChars ? [...letters.segment(word)].map(({ segment }) => segment) : [word]));
}

function findEnd(pieces: string[], maxChars: number): number {
  let fits = 1;
  while (fits < pieces.length && postLength(pieces.slice(0, fits + 1).join("")) <= maxChars) fits++;
  if (fits === pieces.length) return fits;
  const isLongEnough = (end: number) => end >= fits * SMALLEST_SHARE;
  const ends = [PARAGRAPH_END, LINE_END, SENTENCE_END].map((pattern) => pieces.slice(0, fits).reduce((last, piece, index) => (pattern.test(piece) ? index + 1 : last), 0));
  return ends.find(isLongEnough) ?? fits;
}

export function splitPost(text: string, maxChars: number): string[] {
  const parts: string[] = [];
  let pieces = piecesOf(text, maxChars);
  while (pieces.length) {
    const end = findEnd(pieces, maxChars);
    parts.push(pieces.slice(0, end).join("").trim());
    pieces = pieces.slice(end);
  }
  return parts;
}
