import { useState } from "react";

export function useSteadyOrder<T>(items: T[], idOf: (item: T) => string): T[] {
  const [order, setOrder] = useState<string[]>([]);
  const byId = new Map(items.map((item) => [idOf(item), item]));
  const known = new Set(order);
  const next = [...order.filter((id) => byId.has(id)), ...[...byId.keys()].filter((id) => !known.has(id))];
  if (next.length !== order.length || next.some((id, index) => id !== order[index])) setOrder(next);
  return next.flatMap((id) => byId.get(id) ?? []);
}
