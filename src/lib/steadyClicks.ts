const DOUBLE_CLICK_MS = 500;
const SMALLEST_MOVE_PX = 1;

interface Place {
  top: number;
  bottom: number;
}

interface Card {
  onPage: Place;
  seenAt: Place | null;
  movedAt: number;
}

const shift = ({ top, bottom }: Place, by: number): Place => ({ top: top + by, bottom: bottom + by });
const isSettling = ({ movedAt }: Card) => performance.now() - movedAt < DOUBLE_CLICK_MS;

export function ignoreClicksAfterAMove(list: HTMLElement | null) {
  if (!list) return;
  const page = list.closest("dialog, main") ?? document.documentElement;
  const cards = new Map<Element, Card>();
  let scrolled = page.scrollTop;

  const look = () => {
    for (const element of list.children) {
      const place = element.getBoundingClientRect();
      const onPage = shift(place, page.scrollTop);
      const card = cards.get(element);
      const last = card ? shift(card.onPage, -scrolled) : null;
      if (card && last && Math.abs(last.top - place.top) <= SMALLEST_MOVE_PX) cards.set(element, { ...card, onPage });
      else cards.set(element, { onPage, seenAt: card && isSettling(card) ? card.seenAt : last, movedAt: performance.now() });
    }
    scrolled = page.scrollTop;
  };
  const followScroll = () => {
    scrolled = page.scrollTop;
  };
  const around = ({ target }: Event) => [...list.children].find((child) => target instanceof Node && child.contains(target));
  const settle = (event: Event) => {
    const element = around(event);
    const card = element && cards.get(element);
    if (card) cards.set(element, { ...card, movedAt: -Infinity });
  };
  const guard = (event: MouseEvent) => {
    const { clientY, detail } = event;
    const element = around(event);
    const card = element && cards.get(element);
    if (detail === 0 || !card || !isSettling(card)) return;
    if (card.seenAt && clientY >= card.seenAt.top && clientY <= card.seenAt.bottom) return;
    event.preventDefault();
    event.stopPropagation();
  };

  look();
  const changes = new MutationObserver(look);
  changes.observe(list, { childList: true });
  const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(look);
  for (const element of [list, list.parentElement]) if (element) sizes?.observe(element);
  page.addEventListener("scroll", followScroll, { passive: true });
  list.addEventListener("input", settle);
  list.addEventListener("click", guard, true);
  return () => {
    changes.disconnect();
    sizes?.disconnect();
    page.removeEventListener("scroll", followScroll);
    list.removeEventListener("input", settle);
    list.removeEventListener("click", guard, true);
  };
}
