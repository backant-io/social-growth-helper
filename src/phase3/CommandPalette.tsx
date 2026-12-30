import { useMemo, useState } from "react";
import { filterCommands, SHORTCUTS, type PaletteCommand } from "./logic";
import { btn, input, Modal, muted } from "./ui";

interface Props {
  commands: PaletteCommand[];
  onRun: (id: string) => void;
  onClose: () => void;
}

function CloseButton({ onClose }: { onClose: () => void }) {
  return (
    <button type="button" className={btn} onClick={onClose}>
      Close
    </button>
  );
}

function showRow(row: HTMLLIElement | null) {
  row?.scrollIntoView?.({ block: "nearest" });
}

export function CommandPalette({ commands, onRun, onClose }: Props) {
  const [q, setQ] = useState("");
  const [i, setI] = useState(0);
  const shown = useMemo(() => filterCommands(commands, q), [commands, q]);

  const run = (id: string) => {
    onClose();
    onRun(id);
  };

  return (
    <Modal title="Go to" onClose={onClose} actions={<CloseButton onClose={onClose} />}>
      <input
        data-autofocus
        value={q}
        onChange={(e) => {
          setQ(e.target.value);
          setI(0);
        }}
        placeholder="What do you want to do?"
        aria-label="Page or action"
        role="combobox"
        aria-expanded
        aria-controls="palette-list"
        aria-activedescendant={shown[i] ? `palette-${shown[i].id}` : undefined}
        className={`${input} w-full`}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            setI((n) => Math.min(shown.length - 1, n + 1));
          } else if (e.key === "ArrowUp") {
            e.preventDefault();
            setI((n) => Math.max(0, n - 1));
          } else if (e.key === "Enter" && shown[i]) run(shown[i].id);
        }}
      />
      <ul id="palette-list" className="mt-3 max-h-72 overflow-y-auto" role="listbox" aria-label="Pages and actions">
        {shown.map((c, n) => (
          <li
            key={c.id}
            id={`palette-${c.id}`}
            ref={n === i ? showRow : undefined}
            role="option"
            aria-selected={n === i}
            onClick={() => run(c.id)}
            className={`flex cursor-pointer items-center justify-between rounded-lg px-3 py-2 text-sm hover:bg-zinc-100 dark:hover:bg-zinc-800 ${n === i ? "bg-zinc-100 dark:bg-zinc-800" : ""}`}
          >
            <span>{c.label}</span>
            {c.hint && <span className={`text-xs ${muted}`}>{c.hint}</span>}
          </li>
        ))}
      </ul>
      {shown.length === 0 && <p className={`px-3 py-2 text-sm ${muted}`}>Nothing found.</p>}
    </Modal>
  );
}

export function ShortcutHelp({ onClose }: { onClose: () => void }) {
  return (
    <Modal title="Keyboard shortcuts" onClose={onClose} actions={<CloseButton onClose={onClose} />}>
      <dl className="space-y-2 text-sm">
        {SHORTCUTS.map((s) => (
          <div key={s.keys} className="flex items-baseline justify-between gap-4">
            <dt className="font-mono text-xs">{s.keys}</dt>
            <dd className={muted}>{s.label}</dd>
          </div>
        ))}
      </dl>
    </Modal>
  );
}
