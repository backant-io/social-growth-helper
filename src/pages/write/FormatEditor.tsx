import { useState } from "react";
import { btn, btnDanger, btnPrimary, field, Modal, muted } from "../../components/ui";
import { blankBlueprint, syncSlots } from "../../lib/creator";
import type { FormatBlueprint, FormatRecord } from "../../lib/types";

/** Write or edit a template by hand. `{slot}` placeholders in the skeleton become fill-in slots. */
export function FormatEditor({ format, onSave, onClose }: { format: FormatRecord | null; onSave: (bp: FormatBlueprint) => Promise<void>; onClose: () => void }) {
  const [stored] = useState<FormatBlueprint>(() => (format ? { name: format.name, archetype: format.archetype, hook_formula: format.hook_formula, structural_pattern: format.structural_pattern, skeleton: format.skeleton, slots: format.slots, media_hint: format.media_hint } : blankBlueprint()));
  const [bp, setBp] = useState(stored);
  const [isLeaving, setLeaving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const isChanged = bp.name !== stored.name || bp.hook_formula !== stored.hook_formula || bp.skeleton !== stored.skeleton;
  const leave = () => (isChanged ? setLeaving(true) : onClose());
  const ready = bp.name.trim() && bp.skeleton.trim();

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await onSave({ ...bp, slots: syncSlots(bp.skeleton, bp.slots) });
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      title={format ? "Edit template" : "New template"}
      wide
      onClose={leave}
      actions={
        isLeaving ? (
          <>
            <p role="alert" className="mr-auto self-center text-sm">
              Discard your changes?
            </p>
            <button type="button" className={btn} onClick={() => setLeaving(false)}>
              Keep writing
            </button>
            <button type="button" className={btnDanger} onClick={onClose}>
              Discard
            </button>
          </>
        ) : (
          <>
            <button type="button" className={btn} onClick={leave}>
              Cancel
            </button>
            <button type="button" className={btnPrimary} disabled={busy || !ready} onClick={() => void save()}>
              Save
            </button>
          </>
        )
      }
    >
      <div className="space-y-3 text-sm">
        <label className="block">
          <span className={`mb-1 block ${muted}`}>Name</span>
          <input className={field} value={bp.name} maxLength={80} onChange={(e) => setBp({ ...bp, name: e.target.value })} placeholder="Contrarian take with a reason" />
        </label>
        <label className="block">
          <span className={`mb-1 block ${muted}`}>Hook</span>
          <input className={field} value={bp.hook_formula} onChange={(e) => setBp({ ...bp, hook_formula: e.target.value })} placeholder="Reject a popular belief in the first line" />
        </label>
        <label className="block">
          <span className={`mb-1 block ${muted}`}>Skeleton</span>
          <textarea className={`${field} min-h-24 font-mono text-xs`} value={bp.skeleton} onChange={(e) => setBp({ ...bp, skeleton: e.target.value })} placeholder="Unpopular opinion: {belief} is wrong. {reason}" />
          <span className={`mt-1 block text-xs ${muted}`}>Use {"{slot}"} for the parts that change.</span>
        </label>
        {error && <p className="text-rose-600 dark:text-rose-400">{error}</p>}
      </div>
    </Modal>
  );
}
