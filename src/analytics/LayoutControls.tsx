import { useRef, useState, type ReactNode } from "react";
import { btn, btnDanger, btnGhost, btnPrimary, field, input, Modal, PageHeader, Segmented } from "../components/ui";
import type { DashboardLayout } from "./types";

interface LayoutControlsProps {
  activeLayout: DashboardLayout;
  layouts: DashboardLayout[];
  windowDays: number;
  customizeMode: boolean;
  description?: ReactNode;
  onWindowChange: (days: number) => void;
  onToggleCustomize: () => void;
  onOpenBuilder: () => void;
  onSwitchLayout: (layoutId: string) => void;
  onSaveVersion: () => void;
  onRenameLayout: (newName: string) => void;
  onDuplicateLayout: (newName: string) => void;
  onDeleteLayout: () => void;
  onResetStarter: () => void;
}

const MAX_NAME = 80;

function NameDialog({ title, action, name, onSave, onClose }: { title: string; action: string; name: string; onSave: (name: string) => void; onClose: () => void }) {
  const [text, setText] = useState(name);
  const save = () => {
    onSave(text.trim());
    onClose();
  };
  return (
    <Modal
      title={title}
      onClose={onClose}
      actions={
        <>
          <button type="button" className={btn} onClick={onClose}>
            Cancel
          </button>
          <button type="submit" form="layout-name" className={btnPrimary} disabled={!text.trim()}>
            {action}
          </button>
        </>
      }
    >
      <form
        id="layout-name"
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) save();
        }}
      >
        <input data-autofocus aria-label="Name" className={field} maxLength={MAX_NAME} value={text} onChange={(e) => setText(e.target.value)} onFocus={(e) => e.target.select()} />
      </form>
    </Modal>
  );
}

function DeleteDialog({ name, onDelete, onClose }: { name: string; onDelete: () => void; onClose: () => void }) {
  return (
    <Modal
      title="Delete this layout?"
      onClose={onClose}
      actions={
        <>
          <button type="button" data-autofocus className={btn} onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className={btnDanger}
            onClick={() => {
              onDelete();
              onClose();
            }}
          >
            Delete
          </button>
        </>
      }
    >
      <p className="text-sm">{`"${name}" and all its charts go away. You cannot undo this. Your numbers stay.`}</p>
    </Modal>
  );
}

export function LayoutControls({
  activeLayout,
  layouts,
  windowDays,
  customizeMode,
  description,
  onWindowChange,
  onToggleCustomize,
  onOpenBuilder,
  onSwitchLayout,
  onSaveVersion,
  onRenameLayout,
  onDuplicateLayout,
  onDeleteLayout,
  onResetStarter,
}: LayoutControlsProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [dialog, setDialog] = useState<"rename" | "duplicate" | "delete" | null>(null);
  const moreButton = useRef<HTMLButtonElement>(null);
  const label = `${activeLayout.name} (v${activeLayout.version})`;

  const item = "block w-full px-3 py-1.5 text-left hover:bg-zinc-100 dark:hover:bg-zinc-900";
  const choose = (act: () => void) => () => {
    setMenuOpen(false);
    moreButton.current?.focus();
    act();
  };
  return (
    <div className="space-y-4">
      <PageHeader
        title="Analytics"
        description={description}
        actions={
          <>
            <Segmented
              label="Time window"
              value={windowDays}
              options={[7, 30].map((d) => ({ value: d, label: `${d} days` }))}
              onChange={onWindowChange}
            />
            {customizeMode && (
              <button type="button" onClick={onToggleCustomize} className={btn}>
                Done
              </button>
            )}
          </>
        }
      />

      {customizeMode && (
        <div className="flex flex-wrap items-center gap-2 border-y border-zinc-200 py-2 dark:border-zinc-800">
          <select
            aria-label="Dashboard layout version"
            value={activeLayout.id}
            onChange={(e) => onSwitchLayout(e.target.value)}
            className={`${input} py-1 text-xs`}
          >
            {layouts.map((l) => (
              <option key={l.id} value={l.id}>
                {l.name} (v{l.version})
              </option>
            ))}
          </select>
          <button type="button" onClick={onOpenBuilder} className={btnGhost}>
            Add widget
          </button>
          <div className="relative ml-auto">
            <button
              ref={moreButton}
              type="button"
              aria-expanded={menuOpen}
              onClick={() => setMenuOpen((v) => !v)}
              className={btnGhost}
            >
              More
            </button>
            {menuOpen && (
              <div className="absolute right-0 top-9 z-30 w-52 overflow-hidden rounded-lg border border-zinc-200 bg-[var(--bg)] py-1 text-xs shadow-xl dark:border-zinc-800">
                <button type="button" className={item} onClick={choose(onSaveVersion)}>
                  Save new version (v{activeLayout.version + 1})
                </button>
                <button type="button" className={item} onClick={choose(() => setDialog("rename"))}>
                  Rename layout
                </button>
                <button type="button" className={item} onClick={choose(() => setDialog("duplicate"))}>
                  Duplicate layout
                </button>
                <button type="button" className={item} onClick={choose(onResetStarter)}>
                  Reset to starter layout
                </button>
                {layouts.length > 1 && (
                  <button type="button" className={`${item} border-t border-zinc-200 text-red-600 dark:border-zinc-800 dark:text-red-400`} onClick={choose(() => setDialog("delete"))}>
                    Delete this layout
                  </button>
                )}
              </div>
            )}
          </div>
        </div>
      )}

      {dialog === "rename" && <NameDialog title="Rename layout" action="Rename" name={activeLayout.name} onSave={onRenameLayout} onClose={() => setDialog(null)} />}
      {dialog === "duplicate" && <NameDialog title="Duplicate layout" action="Duplicate" name={`${activeLayout.name} Copy`.slice(0, MAX_NAME)} onSave={onDuplicateLayout} onClose={() => setDialog(null)} />}
      {dialog === "delete" && <DeleteDialog name={label} onDelete={onDeleteLayout} onClose={() => setDialog(null)} />}
    </div>
  );
}
