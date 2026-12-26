import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { clearScreen, find, key, show } from "../test/screen";
import { Modal } from "./ui";

beforeEach(clearScreen);

describe("a dialog", () => {
  const isStopped = async (target: HTMLElement, init: KeyboardEventInit) => {
    const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
    await act(async () => target.dispatchEvent(event));
    return event.defaultPrevented;
  };

  it("does not let the Enter key that opened it select its button, because the user did not read it yet", async () => {
    const start = vi.fn();
    await show(
      <Modal title="Post this to X?" onClose={() => undefined} actions={<button data-autofocus>Post</button>}>
        <input aria-label="Posts to find" onKeyDown={start} />
        <textarea aria-label="Your reply" />
      </Modal>,
    );
    expect(document.activeElement).toBe(find("button", "Post"));
    expect(await isStopped(find("button", "Post"), { key: "Enter", repeat: true })).toBe(true);
    expect(await isStopped(find("button", "Post"), { key: "Enter" })).toBe(false);
    await key(find("textbox", "Posts to find"), { key: "Enter", repeat: true });
    expect(start).not.toHaveBeenCalled();
    expect(await isStopped(find("textbox", "Your reply"), { key: "Enter", repeat: true })).toBe(false);
  });
});
