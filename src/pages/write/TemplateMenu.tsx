import { muted } from "../../components/ui";
import type { FormatRecord } from "../../lib/types";

function closeFromOutside(menu: HTMLDetailsElement | null) {
  if (!menu) return;
  const onPointer = ({ target }: PointerEvent) => {
    if (!(target instanceof Node && menu.contains(target))) menu.open = false;
  };
  const onKey = ({ key }: KeyboardEvent) => {
    if (key !== "Escape" || !menu.open) return;
    menu.open = false;
    menu.querySelector("summary")?.focus();
  };
  document.addEventListener("pointerdown", onPointer);
  document.addEventListener("keydown", onKey);
  return () => {
    document.removeEventListener("pointerdown", onPointer);
    document.removeEventListener("keydown", onKey);
  };
}

export function TemplateMenu({ format, onEdit, onArchive }: { format: FormatRecord; onEdit: () => void; onArchive: () => void }) {
  return (
    <details ref={closeFromOutside} className="relative" onClick={(e) => e.stopPropagation()}>
      <summary aria-label={`More for ${format.name}`} className={`cursor-pointer list-none rounded-full px-2 py-0.5 ${muted} hover:bg-zinc-100 dark:hover:bg-zinc-800`}>
        ⋯
      </summary>
      <div className="absolute right-0 z-10 mt-1 w-32 rounded-lg border border-zinc-200 bg-[var(--bg)] py-1 text-sm shadow-md dark:border-zinc-800" onClick={(e) => e.currentTarget.parentElement?.removeAttribute("open")}>
        <button type="button" className="block w-full px-3 py-1.5 text-left hover:bg-zinc-100 dark:hover:bg-zinc-900" onClick={onEdit}>
          Edit
        </button>
        <button type="button" className="block w-full px-3 py-1.5 text-left hover:bg-zinc-100 dark:hover:bg-zinc-900" onClick={onArchive}>
          {format.status === "archived" ? "Restore" : "Archive"}
        </button>
      </div>
    </details>
  );
}
