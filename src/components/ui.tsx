import type { KeyboardEvent, ReactNode } from "react";

export const panel = "border-t border-zinc-200 pt-5 pb-1 first:border-t-0 first:pt-0 dark:border-zinc-800";
export const btn =
  "inline-flex shrink-0 items-center whitespace-nowrap justify-center gap-1.5 rounded-lg border border-zinc-300 bg-transparent px-3.5 py-1.5 text-sm font-medium transition-colors hover:border-zinc-900 hover:bg-zinc-100 disabled:pointer-events-none disabled:opacity-40 dark:border-zinc-700 dark:hover:border-zinc-300 dark:hover:bg-zinc-900";
export const btnPrimary =
  "inline-flex shrink-0 items-center whitespace-nowrap justify-center gap-1.5 rounded-lg border border-zinc-950 bg-zinc-950 px-3.5 py-1.5 text-sm font-medium text-white transition-colors hover:bg-zinc-700 disabled:pointer-events-none disabled:opacity-40 dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950 dark:hover:bg-zinc-300";
export const btnGhost =
  "inline-flex shrink-0 items-center whitespace-nowrap justify-center gap-1.5 rounded-lg px-3 py-1.5 text-sm text-zinc-600 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:pointer-events-none disabled:opacity-40 dark:text-zinc-400 dark:hover:bg-zinc-900 dark:hover:text-zinc-50";
export const btnDanger =
  "inline-flex shrink-0 items-center whitespace-nowrap justify-center gap-1.5 rounded-lg border border-red-600 bg-red-600 px-3.5 py-1.5 text-sm font-medium text-white transition-colors hover:bg-red-500 disabled:pointer-events-none disabled:opacity-40";
export const input =
  "min-w-0 rounded-lg border border-zinc-300 bg-transparent px-3 py-1.5 text-sm transition-colors placeholder:text-zinc-500 hover:border-zinc-400 focus:border-zinc-900 focus:outline-none dark:border-zinc-700 dark:hover:border-zinc-500 dark:focus:border-zinc-100";
export const field = `${input} w-full`;
export const link = "underline underline-offset-2 hover:no-underline disabled:opacity-40";
export const list = "divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800";
export const muted = "text-zinc-600 dark:text-zinc-400";
export const danger = "text-red-600 dark:text-red-400";
export const sectionTitle = "font-display text-base font-semibold tracking-tight";
export const panelTitle = "font-display text-lg font-semibold tracking-tight";
export const subTitle = "text-sm font-medium";

export function chip(active: boolean): string {
  return `rounded-full border px-3 py-1 text-sm transition-colors ${
    active ? "border-zinc-950 bg-zinc-950 text-white dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950" : "border-zinc-300 hover:border-zinc-900 dark:border-zinc-700 dark:hover:border-zinc-300"
  }`;
}

/** Joined pill group for choosing one of a few presets. */
export function Segmented<T extends string | number>({ label, options, value, onChange, disabled }: { label: string; options: Array<{ value: T; label: string }>; value: T | null; onChange: (v: T) => void; disabled?: boolean }) {
  return (
    <div role="group" aria-label={label} className="inline-flex overflow-hidden rounded-lg border border-zinc-300 dark:border-zinc-700">
      {options.map((o, i) => (
        <button
          key={String(o.value)}
          type="button"
          disabled={disabled}
          aria-pressed={value === o.value}
          onClick={() => onChange(o.value)}
          className={`px-3 py-1.5 text-sm transition-colors disabled:opacity-40 ${i > 0 ? "border-l border-zinc-300 dark:border-zinc-700" : ""} ${
            value === o.value ? "bg-zinc-950 text-white dark:bg-zinc-100 dark:text-zinc-950" : "hover:bg-zinc-100 dark:hover:bg-zinc-900"
          }`}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

function stopHeldEnter(e: KeyboardEvent) {
  if (e.key !== "Enter" || !e.repeat || e.target instanceof HTMLTextAreaElement) return;
  e.preventDefault();
  e.stopPropagation();
}

function openDialog(dialog: HTMLDialogElement | null) {
  if (!dialog) return;
  if (dialog.showModal) dialog.showModal();
  else dialog.open = true;
  dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
  return () => dialog.close?.();
}

export function Modal({ title, children, onClose, wide, actions }: { title: string; children: ReactNode; onClose: () => void; wide?: boolean; actions?: ReactNode }) {
  return (
    <dialog
      ref={openDialog}
      aria-label={title}
      onKeyDownCapture={stopHeldEnter}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      className={`m-auto max-h-[90vh] w-[calc(100%-3rem)] flex-col overflow-hidden rounded-2xl border border-zinc-200 bg-[var(--bg)] py-7 text-[var(--fg)] shadow-xl backdrop:bg-zinc-950/50 open:flex dark:border-zinc-800 ${wide ? "max-w-2xl" : "max-w-md"}`}
    >
      <h2 className="mb-2 shrink-0 px-7 text-lg font-semibold">{title}</h2>
      <div data-scrolls className="min-h-0 flex-1 overflow-y-auto px-7 py-1">
        {children}
      </div>
      {actions && <div className="mt-4 flex shrink-0 justify-end gap-2 px-7">{actions}</div>}
    </dialog>
  );
}

type Tone = "info" | "warn" | "error" | "ok";

export function Notice({ tone, children }: { tone: Tone; children: ReactNode }) {
  const bar = { info: "border-zinc-400", warn: "border-amber-500", error: "border-red-600", ok: "border-emerald-600" }[tone];
  return (
    <div role={tone === "error" ? "alert" : "status"} className={`border-l-2 ${bar} bg-zinc-100/70 py-2 pr-3 pl-3.5 text-sm text-zinc-800 dark:bg-zinc-900/60 dark:text-zinc-200`}>
      {children}
    </div>
  );
}

export function ActionNotice({ tone, action, children }: { tone: Tone; action: ReactNode; children: ReactNode }) {
  return (
    <Notice tone={tone}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="min-w-0 flex-1 basis-64">{children}</span>
        <span className="flex gap-2">{action}</span>
      </div>
    </Notice>
  );
}

/** Page title block: one h1 size everywhere, optional one-line description and right-aligned actions. */
export function PageHeader({ title, description, actions }: { title: string; description?: ReactNode; actions?: ReactNode }) {
  return (
    <header className="flex flex-wrap items-start justify-between gap-3 pb-1">
      <div className="min-w-0">
        <h1 className="font-display text-[1.75rem] leading-tight font-semibold tracking-tight">{title}</h1>
        {description && <p className={`mt-1.5 max-w-2xl text-sm leading-relaxed ${muted}`}>{description}</p>}
      </div>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </header>
  );
}

export interface TabItem<T extends string> {
  id: T;
  label: string;
}

const TAB_STEPS: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1 };

export function Tabs<T extends string>({ label, tabs, active, onChange }: { label: string; tabs: Array<TabItem<T>>; active: T; onChange: (id: T) => void }) {
  const move = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = TAB_STEPS[e.key];
    if (!step) return;
    e.preventDefault();
    const next = (tabs.findIndex((t) => t.id === active) + step + tabs.length) % tabs.length;
    e.currentTarget.querySelectorAll<HTMLElement>("[role=tab]")[next]?.focus();
    onChange(tabs[next].id);
  };
  return (
    <div role="tablist" aria-label={label} onKeyDown={move} className="flex flex-wrap gap-1 border-b border-zinc-200 dark:border-zinc-800">
      {tabs.map((t) => (
        <button
          key={t.id}
          type="button"
          role="tab"
          aria-selected={active === t.id}
          tabIndex={active === t.id ? 0 : -1}
          onClick={() => onChange(t.id)}
          className={`-mb-px border-b-2 px-3 py-2 text-sm transition-colors ${
            active === t.id ? "border-zinc-950 font-medium dark:border-zinc-100" : "border-transparent text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100"
          }`}
        >
          {t.label}
        </button>
      ))}
    </div>
  );
}

/** Empty list placeholder. Say what the list is for and what to do next. */
export function EmptyBlock({ title, children, action }: { title?: string; children: ReactNode; action?: ReactNode }) {
  return (
    <div className="relative overflow-hidden rounded-xl border border-zinc-200 px-8 py-12 text-center text-sm dark:border-zinc-800">
      <div aria-hidden="true" className="pointer-events-none absolute inset-0 bg-[radial-gradient(circle_at_1px_1px,var(--dot)_1px,transparent_0)] bg-[length:18px_18px] [mask-image:radial-gradient(ellipse_at_center,black,transparent_75%)]" />
      <div className="relative">
        {title && <p className="font-display text-base font-semibold tracking-tight">{title}</p>}
        <p className={`${title ? "mt-1" : ""} mx-auto max-w-md ${muted}`}>{children}</p>
        {action && <div className="mt-4 flex justify-center gap-2">{action}</div>}
      </div>
    </div>
  );
}

export function LoadingBlock({ label = "Loading...", rows = 3 }: { label?: string; rows?: number }) {
  return (
    <div role="status" aria-live="polite" className="divide-y divide-zinc-200 border-t border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800" aria-label={label}>
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="flex animate-pulse gap-4 py-4">
          <div className="h-8 w-10 rounded bg-zinc-100 dark:bg-zinc-900" />
          <div className="flex-1 space-y-2">
            <div className="h-3 w-1/4 rounded bg-zinc-100 dark:bg-zinc-900" />
            <div className="h-3 w-4/5 rounded bg-zinc-100 dark:bg-zinc-900" />
          </div>
        </div>
      ))}
      <span className="sr-only">{label}</span>
    </div>
  );
}

/** Every screen is a Page: one centred column, one rhythm. Wide screens opt in with `wide`. */
export function Page({ children, wide }: { children: ReactNode; wide?: boolean }) {
  return <div className={`mx-auto space-y-8 ${wide ? "max-w-5xl" : "max-w-3xl"}`}>{children}</div>;
}

/** Secondary or rarely used controls. One quiet line that expands in place. */
export function Disclosure({ summary, children }: { summary: string; children: ReactNode }) {
  return (
    <details className="group border-t border-zinc-200 pt-4 dark:border-zinc-800">
      <summary className="eyebrow flex cursor-pointer list-none items-center justify-between hover:text-zinc-950 dark:hover:text-zinc-50">
        {summary}
        <span aria-hidden="true" className="transition-transform group-open:rotate-45">+</span>
      </summary>
      <div className="mt-4 space-y-4">{children}</div>
    </details>
  );
}
