import { useState } from "react";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, btnPrimary, danger, Disclosure, EmptyBlock, field, list, muted, Segmented } from "../../components/ui";
import { api } from "../../lib/api";
import { errorText, offlineActionHint, useOnlineStatus } from "../../lib/errors";
import type { ExampleKind, ImportCandidate, StyleExample, StyleExampleInput } from "../../lib/types";
import { unsaved, useUnsaved } from "../../lib/unsaved";
import { useLoaded } from "../../lib/useLoaded";

const KINDS: Array<{ value: ExampleKind; label: string }> = [
  { value: "reply", label: "Replies" },
  { value: "ogc", label: "Posts" },
];

const typedExample = unsaved<string>();
const chosenKind = unsaved<ExampleKind>();
const loadExamples = () => api.styleListExamples(null);

function newExample(kind: ExampleKind, text: string, from?: ImportCandidate): StyleExampleInput {
  return { id: null, kind, source_context_text: from?.source_context_text ?? null, example_text: text, why_it_works: null, tags: from?.tags ?? [], pinned: false, source: from?.source ?? "manual", performance_score: null };
}

type Run = (work: () => Promise<string | null>) => Promise<void>;

function ImportFromX({ isBusy, run }: { isBusy: boolean; run: Run }) {
  const online = useOnlineStatus();
  const [kind, setKind] = useState<ExampleKind>("reply");
  const [handle, setHandle] = useState("");
  const [found, setFound] = useState<ImportCandidate[]>([]);
  const [left, setLeft] = useState<ReadonlySet<number>>(new Set());
  const chosen = found.filter((_, index) => !left.has(index));
  const read = () =>
    run(async () => {
      setFound(await api.styleImportExamplesFromBrowser(handle.trim() || null, kind));
      setLeft(new Set());
      return null;
    });
  const save = () =>
    run(async () => {
      for (const example of chosen) await api.styleUpsertExample(newExample(example.kind, example.example_text, example));
      setFound([]);
      return `Added ${chosen.length} ${chosen.length === 1 ? "example" : "examples"}.`;
    });
  const toggle = (index: number) => {
    const next = new Set(left);
    if (!next.delete(index)) next.add(index);
    setLeft(next);
  };
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <Segmented label="What to import" options={KINDS} value={kind} onChange={setKind} />
        <input aria-label="Your handle on X" className={`${field} max-w-56`} placeholder="@yourhandle" value={handle} onChange={(e) => setHandle(e.target.value)} />
        <button type="button" className={btn} disabled={isBusy || !online} title={offlineActionHint(online)} onClick={() => void read()}>
          {isBusy ? "Reading…" : "Read from X"}
        </button>
      </div>
      {found.length > 0 && (
        <>
          <ul className={list}>
            {found.map((example, index) => (
              <li key={example.external_id ?? example.example_text} className="py-2.5">
                <label className="flex items-start gap-3 text-sm">
                  <input type="checkbox" className="mt-1" checked={!left.has(index)} onChange={() => toggle(index)} />
                  <span>{example.example_text}</span>
                </label>
              </li>
            ))}
          </ul>
          <button type="button" className={btnPrimary} disabled={isBusy || chosen.length === 0} onClick={() => void save()}>
            {`Add ${chosen.length}`}
          </button>
        </>
      )}
    </div>
  );
}

function ExampleRow({ example, isBusy, onPin, onDelete }: { example: StyleExample; isBusy: boolean; onPin: () => void; onDelete: () => void }) {
  const kind = example.kind === "reply" ? "Reply" : "Post";
  return (
    <li className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2 py-3.5">
      <div className="min-w-0 flex-1 basis-72">
        <p className="text-[15px] leading-[1.45] whitespace-pre-wrap">{example.example_text}</p>
        <p className={`mt-1 text-sm ${muted}`}>{[kind, example.pinned ? "always used" : null, example.why_it_works].filter(Boolean).join(" · ")}</p>
      </div>
      <span className="flex gap-1">
        <button type="button" className={btnGhost} disabled={isBusy} onClick={onPin}>
          {example.pinned ? "Use sometimes" : "Always use"}
        </button>
        <button type="button" className={btnGhost} disabled={isBusy} onClick={onDelete}>
          Delete
        </button>
      </span>
    </li>
  );
}

export function ExamplesPanel() {
  const examples = useLoaded(loadExamples);
  const kind = useUnsaved(chosenKind) ?? "reply";
  const text = useUnsaved(typedExample) ?? "";
  const [isBusy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run: Run = async (work) => {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      setNote(await work());
      await examples.reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const add = () =>
    run(async () => {
      const parts = await api.styleParsePastedExamples(text, kind);
      for (const part of parts) await api.styleUpsertExample(newExample(kind, part.example_text, part));
      typedExample.settle(text);
      return `Added ${parts.length} ${parts.length === 1 ? "example" : "examples"}.`;
    });
  const pin = ({ profile_id: _profile, created_at: _created, ...example }: StyleExample) =>
    run(async () => {
      await api.styleUpsertExample({ ...example, pinned: !example.pinned });
      return null;
    });
  const remove = (example: StyleExample) =>
    run(async () => {
      await api.styleDeleteExample(example.id);
      return null;
    });
  return (
    <div role="tabpanel" aria-label="Examples" className="space-y-8">
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <textarea aria-label="Example text" rows={3} className={`${field} text-[15px]`} placeholder="Paste replies or posts that sound like you. Put an empty line between them." value={text} onChange={(e) => typedExample.write(e.target.value)} />
        <div className="flex items-center justify-between gap-3">
          <Segmented label="Kind of example" options={KINDS} value={kind} onChange={chosenKind.write} />
          <button type="submit" className={btnPrimary} disabled={isBusy || !text.trim()}>
            Add
          </button>
        </div>
      </form>
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {note && (
        <p role="status" className="text-sm">
          {note}
        </p>
      )}
      {!examples.value && <NotRead what="your examples" {...examples} />}
      {examples.value && examples.error && <ReadFailure what="your examples" error={examples.error} reload={examples.reload} />}
      {examples.value?.length === 0 && <EmptyBlock title="No examples yet">Five of your own texts teach the app more than a long description.</EmptyBlock>}
      {examples.value && examples.value.length > 0 && (
        <ul aria-label="Your examples" className={list}>
          {examples.value.map((example) => (
            <ExampleRow key={example.id} example={example} isBusy={isBusy} onPin={() => void pin(example)} onDelete={() => void remove(example)} />
          ))}
        </ul>
      )}
      <Disclosure summary="Import from X">
        <ImportFromX isBusy={isBusy} run={run} />
      </Disclosure>
    </div>
  );
}
