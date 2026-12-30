import { homeOf, type Go, type SectionId } from "../lib/place";
import { NavIcon } from "./icons";
import { SECTIONS, type Section } from "./sections";

interface Props {
  active: SectionId;
  go: Go;
  locked: boolean;
  badges: Partial<Record<SectionId, number>>;
}

export function Sidebar({ active, go, locked, badges }: Props) {
  const item = ({ id, label }: Section) => {
    const isActive = id === active;
    const isLocked = locked && id !== "settings";
    const waiting = isLocked ? 0 : (badges[id] ?? 0);
    return (
      <li key={id}>
        <button
          type="button"
          onClick={() => go(homeOf(id))}
          aria-current={isActive ? "page" : undefined}
          data-tour={`nav-${id}`}
          className={`relative flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors ${
            isActive
              ? "bg-zinc-200/70 font-medium text-zinc-950 dark:bg-zinc-800/70 dark:text-zinc-50"
              : "text-zinc-600 hover:bg-zinc-200/40 hover:text-zinc-950 dark:text-zinc-400 dark:hover:bg-zinc-800/40 dark:hover:text-zinc-50"
          }`}
        >
          {isActive && <span aria-hidden="true" className="absolute top-2 bottom-2 left-0 w-0.5 rounded-full bg-zinc-950 dark:bg-zinc-100" />}
          <NavIcon id={id} />
          <span className="flex-1">{label}</span>
          {waiting > 0 && (
            <span aria-label={`${waiting} waiting`} className="rounded-full bg-zinc-950 px-1.5 text-[11px] font-semibold text-white dark:bg-zinc-100 dark:text-zinc-950">
              {waiting}
            </span>
          )}
          {isLocked && <span className="eyebrow">locked</span>}
        </button>
      </li>
    );
  };

  return (
    <nav aria-label="Main" data-vibrancy-sidebar className="sidebar-surface flex w-56 shrink-0 flex-col overflow-y-auto border-r border-zinc-200 px-3 pt-5 pb-4 dark:border-zinc-800">
      <div className="mb-7 flex items-center gap-2.5 px-2">
        <span aria-hidden="true" className="grid h-7 w-7 place-items-center rounded-md bg-zinc-950 font-display text-sm font-bold text-white dark:bg-zinc-100 dark:text-zinc-950">
          S
        </span>
        <span className="font-display text-[0.95rem] leading-none font-semibold tracking-tight">
          Social Growth
          <br />
          <span className="font-medium text-zinc-500">Helper</span>
        </span>
      </div>
      <ul className="space-y-0.5">{SECTIONS.filter(({ id }) => id !== "settings").map(item)}</ul>
      <ul className="mt-auto border-t border-zinc-200 pt-3 dark:border-zinc-800">{SECTIONS.filter(({ id }) => id === "settings").map(item)}</ul>
    </nav>
  );
}
