import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ignoreClicksAfterAMove } from "./steadyClicks";

const CARD_PX = 200;
const VIEW_PX = 400;
const BUTTON_AT = 150;
const BUTTON_PX = 32;
const TEXT_AT = 60;

let page: HTMLElement;
let list: HTMLUListElement;
let sizes: () => void;
let clicked: string[];
let stop: (() => void) | undefined;
let above = 0;

const buttonOf = (name: string) => list.children["abcd".indexOf(name)].querySelector("button")!;
const height = () => above + list.children.length * CARD_PX;
const top = (index: number) => above + index * CARD_PX - page.scrollTop;

function add(name: string, before: Element | null = null) {
  const card = document.createElement("li");
  const button = document.createElement("button");
  button.addEventListener("click", () => clicked.push(name));
  card.append(button);
  const cardTop = () => {
    page.scrollTop = Math.min(page.scrollTop, Math.max(0, height() - VIEW_PX));
    return top([...list.children].indexOf(card));
  };
  card.getBoundingClientRect = () => new DOMRect(0, cardTop(), CARD_PX, CARD_PX);
  button.getBoundingClientRect = () => new DOMRect(0, cardTop() + BUTTON_AT - BUTTON_PX / 2, CARD_PX, BUTTON_PX);
  list.insertBefore(card, before);
}

async function clickAt(y: number, detail = 1) {
  await Promise.resolve();
  const card = list.children[Math.floor((y + page.scrollTop - above) / CARD_PX)];
  const isOnButton = Math.abs(((y + page.scrollTop - above) % CARD_PX) - BUTTON_AT) <= BUTTON_PX / 2;
  (isOnButton ? card.querySelector("button")! : card).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, clientX: 1, clientY: y, detail }));
}

function scrollTo(y: number) {
  page.scrollTop = y;
  page.dispatchEvent(new Event("scroll"));
}

const rest = (ms = 1000) => vi.advanceTimersByTime(ms);

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(look: () => void) {
        sizes = look;
      }
      observe() {}
      disconnect() {}
    },
  );
  document.body.innerHTML = "<main><ul></ul></main>";
  page = document.querySelector("main")!;
  list = document.querySelector("ul")!;
  clicked = [];
  above = 0;
  for (const name of ["a", "b", "c", "d"]) add(name);
  stop = ignoreClicksAfterAMove(list);
});

afterEach(() => {
  stop?.();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("ignores the second click of a double click after the first card is gone", async () => {
  rest();
  await clickAt(BUTTON_AT);
  list.children[0].remove();
  for (const wait of [60, 240, 199]) {
    await clickAt(BUTTON_AT);
    rest(wait);
  }
  expect(clicked).toEqual(["a"]);
  rest();
  await clickAt(BUTTON_AT);
  expect(clicked).toEqual(["a", "b"]);
});

it("ignores a click when a new card moved a different post under the pointer", async () => {
  rest();
  add("new", list.children[0]);
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual([]);
});

it("ignores a click when the last card is gone and the page scrolls back by itself", async () => {
  scrollTo(height() - VIEW_PX);
  rest();
  await clickAt(CARD_PX + BUTTON_AT);
  list.lastElementChild?.remove();
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual(["d"]);
});

it("accepts a click at once on the post in which the user typed after the move", async () => {
  rest();
  list.children[0].remove();
  await Promise.resolve();
  list.children[0].dispatchEvent(new Event("input", { bubbles: true }));
  await clickAt(BUTTON_AT);
  expect(clicked).toEqual(["b"]);
});

it("ignores a click on a list that just opened under the pointer", async () => {
  await clickAt(BUTTON_AT);
  expect(clicked).toEqual([]);
});

it("accepts a click when the same button was under the pointer before a small move", async () => {
  rest();
  above = 10;
  sizes();
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual(["b"]);
});

it("ignores a click when a different part of the same post was under the pointer", async () => {
  above = BUTTON_AT - TEXT_AT;
  sizes();
  rest();
  above = 0;
  sizes();
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual([]);
  rest();
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual(["b"]);
});

it("ignores a click after a bar outside of the list moved all posts", async () => {
  rest();
  above = CARD_PX;
  page.before(document.createElement("div"));
  await clickAt(CARD_PX + BUTTON_AT);
  rest(200);
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual([]);
  rest();
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual(["a"]);
});

it("ignores a click after a move that nothing announced", async () => {
  rest();
  above = CARD_PX;
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual([]);
});

it("ignores a click on a button that was off until now, but not after the user typed in that post", async () => {
  buttonOf("b").disabled = true;
  buttonOf("c").disabled = true;
  await Promise.resolve();
  rest();
  buttonOf("b").disabled = false;
  await clickAt(CARD_PX + BUTTON_AT);
  expect(clicked).toEqual([]);
  buttonOf("c").disabled = false;
  list.children[2].dispatchEvent(new Event("input", { bubbles: true }));
  await clickAt(2 * CARD_PX + BUTTON_AT);
  expect(clicked).toEqual(["c"]);
});

it("accepts a click at once in a menu that the user opened", async () => {
  rest();
  const choice = document.createElement("button");
  choice.setAttribute("role", "menuitem");
  choice.addEventListener("click", () => clicked.push("menu"));
  list.children[0].append(choice);
  await Promise.resolve();
  choice.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 }));
  expect(clicked).toEqual(["menu"]);
});

it("accepts a click after a scroll, on a card above the change, and from the keyboard", async () => {
  rest();
  scrollTo(CARD_PX);
  await clickAt(BUTTON_AT);
  scrollTo(0);
  add("e");
  await clickAt(BUTTON_AT);
  list.children[0].remove();
  await clickAt(BUTTON_AT, 0);
  expect(clicked).toEqual(["b", "a", "b"]);
});
