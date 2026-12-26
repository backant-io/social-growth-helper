import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { forgetUnsaved } from "../lib/unsaved";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root | null = null;

export async function settle(): Promise<void> {
  await act(async () => {
    for (let turn = 0; turn < 40; turn++) await Promise.resolve();
  });
}

export async function show(page: ReactNode): Promise<HTMLElement> {
  const element = document.createElement("div");
  document.body.append(element);
  root = createRoot(element);
  await act(async () => root?.render(page));
  await settle();
  return element;
}

export async function clearElementsOnly(): Promise<void> {
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
}

export async function clearScreen(): Promise<void> {
  await clearElementsOnly();
  localStorage.clear();
  forgetUnsaved();
}

function nameOf(element: Element): string {
  const isField = element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement;
  const words = isField ? element.labels?.[0]?.querySelector("span")?.textContent ?? element.labels?.[0]?.textContent : element.textContent;
  return (element.getAttribute("aria-label") ?? words ?? "").trim();
}

export function find(role: "button" | "textbox" | "tab" | "region" | "dialog", name: string | RegExp, within: ParentNode = document.body): HTMLElement {
  const selector = { button: "button:not([role])", textbox: "textarea, input", tab: "[role=tab]", region: "section", dialog: "dialog" }[role];
  const all = [...within.querySelectorAll<HTMLElement>(selector)];
  const match = all.find((element) => (typeof name === "string" ? nameOf(element) === name : name.test(nameOf(element))));
  if (!match) throw new Error(`No ${role} ${name}. There is: ${all.map(nameOf).join(" | ")}\n${document.body.textContent}`);
  return match;
}

export async function press(role: "button" | "tab", name: string | RegExp, within?: ParentNode): Promise<void> {
  const element = find(role, name, within);
  if (element.matches(":disabled")) throw new Error(`${role} ${name} is disabled`);
  await act(async () => element.click());
  await settle();
}

export async function type(field: HTMLElement, text: string): Promise<void> {
  const prototype = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  await act(async () => {
    Object.getOwnPropertyDescriptor(prototype, "value")?.set?.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

export async function focus(field: HTMLElement): Promise<void> {
  await act(async () => {
    field.blur();
    field.focus();
  });
}

export async function key(target: EventTarget, init: KeyboardEventInit): Promise<void> {
  await act(async () => {
    target.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
  });
  await settle();
}
