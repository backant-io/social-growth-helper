import assert from "node:assert/strict";

const MIN_CONTRAST = 4.5;

function readProblems(minContrast) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1;
  const context = canvas.getContext("2d", { willReadFrequently: true });
  const read = (color) => {
    context.clearRect(0, 0, 1, 1);
    context.fillStyle = color;
    context.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = context.getImageData(0, 0, 1, 1).data;
    return { rgb: [r, g, b], alpha: a / 255 };
  };
  const blend = (top, bottom, alpha) => top.map((part, index) => part * alpha + bottom[index] * (1 - alpha));
  const light = (rgb) => {
    const [r, g, b] = rgb.map((part) => part / 255).map((part) => (part <= 0.03928 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (a, b) => {
    const [high, low] = [light(a), light(b)].sort((x, y) => y - x);
    return (high + 0.05) / (low + 0.05);
  };
  const parentsOf = (element) => (element ? [element, ...parentsOf(element.parentElement)] : []);
  const backgroundOf = (element) =>
    parentsOf(element)
      .reverse()
      .reduce((below, parent) => {
        const { rgb, alpha } = read(getComputedStyle(parent).backgroundColor);
        return blend(rgb, below, alpha);
      }, read(getComputedStyle(document.body).backgroundColor).rgb);
  const opacityOf = (element) => parentsOf(element).reduce((all, parent) => all * Number(getComputedStyle(parent).opacity), 1);
  const isShown = (element) => element.checkVisibility({ checkVisibilityCSS: true, opacityProperty: true }) && !element.closest("[inert], :disabled, .sr-only, [aria-hidden=true]");
  const describe = (element) => `"${(element.textContent || element.getAttribute("placeholder") || "").trim().slice(0, 50)}"`;
  const check = (element, color, words) => {
    const background = backgroundOf(element);
    const { rgb, alpha } = read(color);
    const ratio = contrast(blend(rgb, background, alpha * opacityOf(element)), background);
    return ratio < minContrast ? [`contrast ${ratio.toFixed(2)}: ${words}`] : [];
  };

  const scope = document.querySelector("dialog[open]") ?? document.body;
  const texts = [...scope.querySelectorAll("*")].filter((element) => isShown(element) && [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()));
  const fields = [...scope.querySelectorAll("input[placeholder], textarea[placeholder]")].filter((field) => isShown(field) && !field.value);
  const lowContrast = [
    ...texts.flatMap((element) => check(element, element instanceof SVGElement ? getComputedStyle(element).fill : getComputedStyle(element).color, describe(element))),
    ...fields.flatMap((field) => check(field, getComputedStyle(field, "::placeholder").color, `placeholder ${describe(field)}`)),
  ];
  const main = document.querySelector("main");
  const wide = [document.documentElement, main].filter((element) => element.scrollWidth > element.clientWidth).map((element) => `${element.tagName} is wider than the window: ${element.scrollWidth} > ${element.clientWidth}`);
  const cut = [...document.querySelectorAll("button, a, h1, h2")].filter((element) => isShown(element) && element.scrollWidth > element.clientWidth + 1 && getComputedStyle(element).display !== "inline").map((element) => `cut off: ${describe(element)}`);
  return [...new Set([...lowContrast, ...wide, ...cut])];
}

export function readLook(page) {
  return page.evaluate(readProblems, MIN_CONTRAST);
}

const FOCUS_LIMIT = 200;

export async function checkKeyboard(page, name) {
  const missed = await page.evaluate(() => {
    document.activeElement?.blur();
    const isReachable = (element) => element.checkVisibility() && !element.closest("[inert], :disabled, details:not([open]) > :not(summary)") && element.tabIndex >= 0;
    window.controlsToReach = new Set([...document.querySelectorAll("button, a[href], input, textarea, select, summary")].filter(isReachable));
    return window.controlsToReach.size;
  });
  assert.ok(missed > 0, `${name} has no controls`);
  for (let count = 0; count < FOCUS_LIMIT; count++) {
    await page.keyboard.press("Tab");
    const left = await page.evaluate(() => {
      const element = document.activeElement;
      const style = getComputedStyle(element);
      const box = element.closest("[class*=focus-within]") ?? element;
      const isMarked = style.outlineStyle !== "none" || getComputedStyle(box).borderStyle !== "none";
      if (window.controlsToReach.delete(element) && !isMarked) throw new Error(`No focus mark on "${element.textContent}"`);
      return window.controlsToReach.size;
    });
    if (left === 0) return;
  }
  const left = await page.evaluate(() => [...window.controlsToReach].map((element) => element.outerHTML.slice(0, 160)));
  assert.deepEqual(left, [], `${name}: Tab does not reach these controls`);
}
