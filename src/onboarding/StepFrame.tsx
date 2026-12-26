import type { ReactNode } from "react";
import { btnGhost } from "../components/ui";

function focusTitle(title: HTMLHeadingElement | null) {
  title?.focus();
}

export function StepTitle({ children }: { children: ReactNode }) {
  return (
    <h2 ref={focusTitle} tabIndex={-1} className="mb-2 text-[1.75rem] leading-tight font-semibold outline-none">
      {children}
    </h2>
  );
}

export function StepFooter({ onBack, children }: { onBack?: () => void; children: ReactNode }) {
  return (
    <div className="mt-4 flex items-center gap-2 border-t border-zinc-200 pt-4 dark:border-zinc-800">
      {onBack && (
        <button type="button" onClick={onBack} className={btnGhost}>
          Back
        </button>
      )}
      <span className="ml-auto flex items-center gap-2">{children}</span>
    </div>
  );
}
