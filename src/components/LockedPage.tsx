import { btnPrimary } from "./ui";

export function LockedPage({ title, onReviewRules }: { title: string; onReviewRules: () => void }) {
  return (
    <div className="mx-auto flex h-full max-w-md flex-col items-center justify-center text-center">
      <span className="eyebrow mb-3">Locked</span>
      <h1 className="mb-2 font-display text-[1.75rem] font-semibold tracking-tight">{title}</h1>
      <p className="mb-4 text-sm text-zinc-600 dark:text-zinc-400">Read and confirm the rules to open this page.</p>
      <button type="button" onClick={onReviewRules} className={btnPrimary}>
        Read the rules
      </button>
    </div>
  );
}
