import { describe, expect, it } from "vitest";
import { storeEdits, unsaved, withEdits, type Edits } from "./unsaved";

interface Voice {
  text: string;
  words: string[];
}

const STORED: Voice = { text: "Short.", words: ["game changer", "delve"] };
const edited = (from: string[], to: string[]): Edits<Voice> => ({ words: { from, to } });

describe("changes that are not saved", () => {
  it.each([
    ["a word that was added elsewhere", ["delve"], ["delve", "synergy"], ["delve", "synergy", "game changer"]],
    ["a word that was removed elsewhere", ["delve", "unlock", "game changer"], ["delve", "unlock", "game changer", "synergy"], ["delve", "game changer", "synergy"]],
    ["a word that the user removed", ["game changer", "delve"], ["game changer"], ["game changer"]],
    ["a word that both added", ["delve"], ["delve", "Game Changer"], ["delve", "Game Changer"]],
  ])("respect %s", (_, from, to, words) => {
    expect(withEdits(STORED, edited(from, to))).toEqual({ text: "Short.", words });
  });

  it("go away when the user writes the stored text again", () => {
    expect(withEdits({ ...STORED, text: "New." }, { text: { from: "Short.", to: "Short." } }).text).toBe("New.");
  });

  it("stay when the user makes them while the save is in work", async () => {
    const store = unsaved<Edits<Voice>>();
    store.write({ text: { from: "Short.", to: "First." }, ...edited(STORED.words, [...STORED.words, "synergy"]) });
    const saved = await storeEdits(store, async () => STORED, async (next) => {
      store.write({ ...store.read(), ...edited(STORED.words, STORED.words) });
      return next;
    });
    expect(saved).toEqual({ text: "First.", words: ["game changer", "delve", "synergy"] });
    expect(withEdits(saved, store.read())).toEqual({ text: "First.", words: STORED.words });
  });

  it("stay after a save that the app refuses", async () => {
    const store = unsaved<Edits<Voice>>();
    store.write({ text: { from: "Short.", to: "First." } });
    const refuse = () => Promise.reject(new Error("The text is too long."));
    await expect(storeEdits(store, async () => STORED, refuse)).rejects.toThrow("The text is too long.");
    expect(withEdits(STORED, store.read()).text).toBe("First.");
  });
});
