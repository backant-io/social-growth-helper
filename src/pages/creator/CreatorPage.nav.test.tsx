import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, expect, it } from "vitest";
import { CreatorPage } from "./CreatorPage";

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

const settle = async () => {
  await act(async () => {
    for (let i = 0; i < 20; i++) await Promise.resolve();
  });
};

let root: ReturnType<typeof createRoot> | null = null;

async function show() {
  const el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
  await act(async () => root?.render(<CreatorPage locked={false} />));
  await settle();
  return el;
}

const button = (root: ParentNode, label: string) => {
  const found = [...root.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);
  if (!found) throw new Error(`no button ${label} in: ${(root as HTMLElement).textContent}`);
  return found;
};

beforeEach(() => {
  root?.unmount();
  root = null;
  document.body.innerHTML = "";
  localStorage.clear();
});

it("keeps one Creator home with Next, Write, and Places, and no Compose or Growth hacking tabs", async () => {
  const el = await show();
  expect(el.textContent).toContain("Creator");
  expect(el.textContent).toContain("Find viral formats");
  expect(el.querySelector('[aria-label="Next"]')).not.toBeNull();
  expect(el.textContent).toContain("Not now");
  expect(el.querySelector('[aria-label="Places"]')).not.toBeNull();
  expect(el.querySelector('[aria-label="Templates"]')).not.toBeNull();
  expect(el.textContent).toContain("Contrarian take with a reason");
  expect(el.textContent).toContain("Thread gap");
  expect(el.textContent).toContain("Best time");
  expect(el.textContent).not.toContain("Growth hacking");
  expect([...el.querySelectorAll("button")].map((b) => b.textContent?.trim())).not.toContain("Compose");
  expect(el.textContent).not.toContain("Auto Plug");
  expect(el.textContent).not.toContain("Evergreen");
  expect(el.textContent).not.toContain("Auto RT");
});

const places: Array<{ label: string; proof: string }> = [
  { label: "First hour", proof: "Watch a post" },
  { label: "Viral posts", proof: "Pending" },
  { label: "Library", proof: "Picked for you" },
  { label: "Research", proof: "Run research" },
  { label: "Profiles", proof: "Watching" },
  { label: "DMs", proof: "Nothing sends until you confirm" },
];

for (const place of places) {
  it(`opens ${place.label} from Places and returns home`, async () => {
    const el = await show();
    await act(async () => button(el, place.label).click());
    await settle();
    expect(el.textContent).toContain(`← Creator · ${place.label}`);
    expect(el.textContent).toContain(place.proof);
    expect(el.querySelector('[aria-label="Places"]')).toBeNull();
    await act(async () => button(el, `← Creator · ${place.label}`).click());
    await settle();
    expect(el.querySelector('[aria-label="Places"]')).not.toBeNull();
    expect(el.querySelector('[aria-label="Templates"]')).not.toBeNull();
  });
}

it("Find viral formats searches posts and prepares templates instead of opening Profiles", async () => {
  const el = await show();
  await act(async () => button(el, "Find viral formats").click());
  await settle();
  expect(el.textContent).not.toContain("Watch a few profiles first");
  expect(el.textContent).not.toContain("← Creator · Profiles");
  expect(el.querySelector('[aria-label="Places"]')).not.toBeNull();
  expect(el.textContent).toMatch(/Prepared \d+ new templates?|viral posts? ready/);
  expect(el.textContent).toContain("Lesson nobody tells you");
});

it("Not now leaves Write on the home screen", async () => {
  const el = await show();
  await act(async () => button(el, "Not now").click());
  await settle();
  expect(el.querySelector('[aria-label="Next"]')).toBeNull();
  expect(el.querySelector('[aria-label="Templates"]')).not.toBeNull();
  expect(el.querySelector('[aria-label="Places"]')).not.toBeNull();
});
