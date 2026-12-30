import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { creatorApi } from "../lib/creatorApi";
import type { Generated } from "../lib/types";
import { compose, resetCompose } from "../pages/write/compose";
import { learningApi } from "./api";
import { DataPanel } from "./DataPanel";

const FILE = "/Users/tester/Downloads/export.zip";
const BACKUP = "/Users/tester/backups/before.db";

describe("Your data", () => {
  let host: HTMLElement;
  let root: Root;
  const onDataChanged = vi.fn<() => void>();

  beforeEach(async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.stubGlobal("confirm", () => false);
    vi.spyOn(learningApi, "pickImportFile").mockResolvedValue(FILE);
    vi.spyOn(learningApi, "pickExportFile").mockResolvedValue(FILE);
    const result = await learningApi.importData(FILE);
    vi.spyOn(learningApi, "importData").mockResolvedValue({ ...result, safety_backup: BACKUP, warnings: ["This export has no settings."] });
    vi.spyOn(learningApi, "exportData");
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    await act(async () => root.render(<DataPanel onDataChanged={onDataChanged} />));
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    localStorage.clear();
    resetCompose();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    onDataChanged.mockClear();
  });

  const text = () => host.textContent ?? "";
  const click = async (label: string) => {
    const button = Array.from(host.querySelectorAll("button")).find((b) => b.textContent === label);
    if (!button) throw new Error(`there is no button ${label}`);
    await act(async () => button.click());
  };

  const typeDelete = async () => {
    const field = host.querySelector<HTMLInputElement>("[aria-label='Type DELETE to confirm']");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(field, "DELETE");
      field?.dispatchEvent(new Event("input", { bubbles: true }));
    });
  };

  it("asks in the page before an import, because the web view of the app answers no to each confirm()", async () => {
    await click("Choose a file");
    expect(text()).toContain("It replaces all data on this computer.");
    expect(learningApi.importData).not.toHaveBeenCalled();

    await click("Replace my data");
    expect(learningApi.importData).toHaveBeenCalledWith(FILE);
    expect(onDataChanged).toHaveBeenCalledOnce();
    expect(text()).toContain(BACKUP);
    expect(text()).toContain("This export has no settings.");
  });

  const importFile = async () => {
    await click("Choose a file");
    await click("Replace my data");
  };
  const deleteAll = async () => {
    await click("Delete everything");
    await typeDelete();
    await click("Delete all data");
  };

  it.each([
    ["keeps the text of the Write page after an import", importFile, "A text that I typed."],
    ["forgets the text of the Write page after the deletion", deleteAll, ""],
  ])("%s, and shows no answer of the AI that comes later", async (_, change, left) => {
    const [{ key }] = compose().get().parts;
    compose().write(key, "A text that I typed.");
    let answer = (_result: Generated) => {};
    const make = () => new Promise<Generated>((resolve) => (answer = resolve));
    const begun = compose().begin({ label: "Hook ideas", source: null, asThread: false, make });
    await change();
    const late = await creatorApi().createBlank(null, "An answer that comes late.");
    answer({ batch_id: "b", drafts: [late] });
    await begun;
    const expected = { parts: [{ text: left }], versions: { kind: "none" }, removed: [] };
    expect(compose().get()).toMatchObject(expected);
    resetCompose();
    expect(compose().get()).toMatchObject(expected);
  });

  it("keeps each part of a thread, the earlier text and Undo after an import, and only the link to a draft that is gone goes away", async () => {
    const creator = creatorApi();
    const [one, two, three, version] = await Promise.all(["one", "two", "three", "a version of the AI"].map((words) => creator.createBlank(null, words)));
    const [{ key }] = compose().get().parts;
    compose().write(key, "My earlier text.");
    await compose().begin({ label: "Hook ideas", source: null, asThread: false, make: async () => ({ batch_id: "b", drafts: [version] }) });
    compose().pick(version);
    await compose().open([one, two, three]);
    const [, second, third] = compose().get().parts;
    compose().write(second.key, "two, but better");
    compose().removePart(third.key);
    const linksBefore = compose().get().parts.map(({ draft }) => draft?.id);
    const allDrafts = creator.drafts.bind(creator);
    vi.spyOn(creator, "drafts").mockImplementation(async (ids) => (await allDrafts(ids)).filter(({ id }) => id === one.id));

    await importFile();

    const { parts, removed, error } = compose().get();
    expect(linksBefore).toEqual([one.id, two.id]);
    expect(parts.map(({ text, draft }) => [text, draft?.id])).toEqual([["one", one.id], ["two, but better", undefined]]);
    expect(removed).toMatchObject([{ kind: "part", parts: [{ text: "three", draft: null }] }]);
    expect(JSON.stringify(compose().get().versions)).toContain("My earlier text.");
    expect(JSON.stringify(compose().get().versions)).not.toContain("a version of the AI");
    expect(error).toBeNull();
    compose().undo();
    expect(compose().get().parts.map((part) => part.text)).toEqual(["one", "two, but better", "three"]);
  });

  it("says before the deletion that the text in Write goes away, and before an import that it stays", async () => {
    await click("Delete everything");
    expect(text()).toContain("Removes your drafts, the text that you typed in Write,");
    await click("Choose a file");
    expect(host.querySelector("dialog")?.textContent).toContain("The text that you typed in Write stays.");
  });

  it("imports nothing after Keep my data or a closed file window", async () => {
    await click("Choose a file");
    await click("Keep my data");
    vi.mocked(learningApi.pickImportFile).mockResolvedValue(null);
    await click("Choose a file");
    expect(host.querySelector("dialog")).toBeNull();
    expect(learningApi.importData).not.toHaveBeenCalled();
  });

  it("exports to the file of the file window, and nothing after Cancel", async () => {
    await click("Export");
    expect(learningApi.exportData).toHaveBeenCalledWith(FILE);
    expect(text()).toContain(`to ${FILE}`);
    vi.mocked(learningApi.exportData).mockClear();
    vi.mocked(learningApi.pickExportFile).mockResolvedValue(null);
    await click("Export");
    expect(learningApi.exportData).not.toHaveBeenCalled();
  });

  it("deletes the text of the Write page with all other data", async () => {
    const [part] = compose().get().parts;
    compose().write(part.key, "Nobody may read this after the deletion.");
    await deleteAll();
    expect(JSON.stringify(localStorage)).not.toContain("Nobody may read this");
    expect(compose().get().parts.map((p) => p.text)).toEqual([""]);
  });
});
