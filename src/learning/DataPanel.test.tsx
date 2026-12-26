import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
    ["an import", importFile],
    ["the deletion", deleteAll],
  ])("forgets the text of the Write page after %s, also when the AI answers later", async (_, change) => {
    const [{ key }] = compose().get().parts;
    compose().write(key, "A text for the old data.");
    let answer = (_result: Generated) => {};
    const make = () => new Promise<Generated>((resolve) => (answer = resolve));
    const begun = compose().begin({ label: "Hook ideas", source: null, asThread: false, make });
    await change();
    answer({ batch_id: "b", drafts: [] });
    await begun;
    resetCompose();
    expect(compose().get()).toMatchObject({ parts: [{ text: "" }], versions: { kind: "none" }, removed: [] });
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
