const DOUBLE_CLICK_MS = 500;
const SMALLEST_MOVE_PX = 1;
const CONTROLS = "a, button, label, textarea";
const OPENED_BY_THE_USER = "[role=menuitem]";
const NOWHERE: Place = { left: Infinity, top: Infinity, right: -Infinity, bottom: -Infinity };

interface Place {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

interface Control {
  onPage: Place;
  steady: Place;
  isOff: boolean;
  movedAt: number;
}

const shift = ({ left, top, right, bottom }: Place, by: number): Place => ({ left, top: top + by, right, bottom: bottom + by });
const overlap = (a: Place, b: Place): Place => ({ left: Math.max(a.left, b.left), top: Math.max(a.top, b.top), right: Math.min(a.right, b.right), bottom: Math.min(a.bottom, b.bottom) });
const isSamePlace = (a: Place, b: Place) => Math.abs(a.top - b.top) <= SMALLEST_MOVE_PX && Math.abs(a.left - b.left) <= SMALLEST_MOVE_PX;
const isInside = ({ left, top, right, bottom }: Place, x: number, y: number) => x >= left && x <= right && y >= top && y <= bottom;
const isSettling = ({ movedAt }: Control) => performance.now() - movedAt < DOUBLE_CLICK_MS;

export function ignoreClicksAfterAMove(list: HTMLElement | null) {
  if (!list) return;
  const page = list.closest("[data-scrolls], main") ?? document.documentElement;
  const controls = new WeakMap<Element, Control>();
  let scrolled = page.scrollTop;

  const see = (element: Element) => {
    const place = element.getBoundingClientRect();
    const isOff = element.matches(":disabled");
    const last = controls.get(element);
    const known = last?.isOff === isOff ? last : undefined;
    const isMoved = known ? !isSamePlace(shift(known.onPage, -scrolled), place) : !element.matches(OPENED_BY_THE_USER);
    const steady = known ? shift(isSettling(known) ? known.steady : known.onPage, -scrolled) : NOWHERE;
    controls.set(element, {
      onPage: shift(place, page.scrollTop),
      steady: shift(overlap(steady, place), page.scrollTop),
      isOff,
      movedAt: isMoved ? performance.now() : (known?.movedAt ?? -Infinity),
    });
  };
  const look = () => {
    for (const element of list.children) see(element);
    for (const element of list.querySelectorAll(CONTROLS)) see(element);
    scrolled = page.scrollTop;
  };
  const followScroll = () => {
    scrolled = page.scrollTop;
  };
  const cardOf = (target: Element) => [...list.children].find((child) => child.contains(target));
  const settle = ({ target }: Event) => {
    const card = target instanceof Element ? cardOf(target) : undefined;
    if (!card) return;
    look();
    for (const element of [card, ...card.querySelectorAll(CONTROLS)]) {
      const control = controls.get(element);
      if (control) controls.set(element, { ...control, movedAt: -Infinity });
    }
  };
  const guard = (event: MouseEvent) => {
    const { clientX, clientY, detail, target } = event;
    if (detail === 0 || !(target instanceof Element)) return;
    look();
    const element = target.closest("label") ?? target.closest(CONTROLS) ?? cardOf(target);
    const control = element && controls.get(element);
    if (!control || !isSettling(control) || isInside(shift(control.steady, -scrolled), clientX, clientY)) return;
    event.preventDefault();
    event.stopPropagation();
  };

  look();
  const changes = new MutationObserver(look);
  changes.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled"] });
  const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(look);
  for (const element of [list, list.parentElement, page]) if (element) sizes?.observe(element);
  page.addEventListener("scroll", followScroll, { passive: true });
  document.addEventListener("input", settle);
  list.addEventListener("click", guard, true);
  return () => {
    changes.disconnect();
    sizes?.disconnect();
    page.removeEventListener("scroll", followScroll);
    document.removeEventListener("input", settle);
    list.removeEventListener("click", guard, true);
  };
}
