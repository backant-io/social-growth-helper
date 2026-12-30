import type { ScoutHelp } from "./scoutHelp";
import { btn, Notice } from "./ui";

interface Props {
  help: ScoutHelp;
  busy: boolean;
  onStep: () => void;
}

export function ScoutHelpNotice({ help, busy, onStep }: Props) {
  return (
    <Notice tone="warn">
      <div className="flex flex-wrap items-center justify-between gap-3" data-testid="scout-help">
        <span>{help.message}</span>
        <button type="button" className={btn} onClick={onStep} disabled={busy}>
          {busy ? "One moment..." : help.label}
        </button>
      </div>
    </Notice>
  );
}
