import { useState, type MouseEvent, type ReactNode } from "react";
import { errorText } from "../lib/errors";
import { btn, btnPrimary, danger, muted } from "./ui";

type Result = { kind: "none" } | { kind: "saving" } | { kind: "saved"; text: string } | { kind: "failed"; reason: string };

interface Props<R> {
  label: string;
  onSave: () => Promise<R>;
  resultText?: (result: R) => string;
  isChanged: boolean;
  children: ReactNode;
  isMain?: boolean;
  canSave?: boolean;
  actions?: ReactNode;
}

export function SaveForm<R>({ label, onSave, resultText = () => "Saved.", isChanged, children, isMain = false, canSave = true, actions }: Props<R>) {
  const [result, setResult] = useState<Result>({ kind: "none" });
  const isSaving = result.kind === "saving";
  const isReady = isChanged && canSave && !isSaving;
  const save = async () => {
    setResult({ kind: "saving" });
    try {
      setResult({ kind: "saved", text: resultText(await onSave()) });
    } catch (e) {
      setResult({ kind: "failed", reason: errorText(e) });
    }
  };
  const forget = () => {
    if (!isSaving) setResult({ kind: "none" });
  };
  const forgetAfterButton = ({ target }: MouseEvent) => {
    if (target instanceof HTMLButtonElement && target.type === "button") forget();
  };
  return (
    <form
      noValidate
      className="space-y-4"
      onChange={forget}
      onClick={forgetAfterButton}
      onSubmit={(e) => {
        e.preventDefault();
        if (isReady) void save();
      }}
    >
      {children}
      <div className="flex flex-wrap items-center gap-3">
        <button type="submit" className={isMain ? btnPrimary : btn} disabled={!isReady}>
          {isSaving ? "Saving…" : label}
        </button>
        {actions}
        {result.kind === "none" && isChanged && <p className={`text-sm ${muted}`}>Not saved yet.</p>}
        {result.kind === "saved" && (
          <p role="status" className="text-sm">
            {result.text}
          </p>
        )}
        {result.kind === "failed" && (
          <p role="alert" className={`min-w-0 flex-1 basis-64 text-sm ${danger}`}>
            Not saved: {result.reason}
          </p>
        )}
      </div>
    </form>
  );
}
