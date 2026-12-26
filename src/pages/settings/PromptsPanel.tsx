import { useState } from "react";
import { NotRead } from "../../components/ReadFailure";
import { SaveForm } from "../../components/SaveForm";
import { btnGhost, danger, field, muted, panel, panelTitle } from "../../components/ui";
import { api } from "../../lib/api";
import { errorText } from "../../lib/errors";
import { TASK_METAS, type PromptTemplate, type TaskType } from "../../lib/types";
import { unsaved, useUnsaved } from "../../lib/unsaved";
import { useLoaded } from "../../lib/useLoaded";

type PromptText = Pick<PromptTemplate, "system_prompt" | "user_template">;

const typedPrompts = unsaved<Partial<Record<TaskType, PromptText>>>();
const loadPrompts = () => api.llmListPrompts();

function PromptForm({ prompt, onChanged }: { prompt: PromptTemplate; onChanged: () => Promise<void> }) {
  const typed = useUnsaved(typedPrompts);
  const [error, setError] = useState<string | null>(null);
  const task = prompt.task_type;
  const { system_prompt, user_template } = typed?.[task] ?? prompt;
  const change = (part: Partial<PromptText>) => typedPrompts.write({ ...typed, [task]: { system_prompt, user_template, ...part } });
  const useStored = async () => {
    await onChanged();
    typedPrompts.write({ ...typedPrompts.read(), [task]: undefined });
  };
  const save = async () => {
    await api.llmSavePromptOverride(task, system_prompt, user_template);
    await useStored();
    return "Saved.";
  };
  const reset = () => {
    setError(null);
    void api
      .llmResetPrompt(task)
      .then(useStored)
      .catch((e) => setError(errorText(e)));
  };
  return (
    <SaveForm
      label="Save prompt"
      onSave={save}
      isChanged={typed?.[task] !== undefined}
      actions={
        prompt.is_override && (
          <button type="button" className={btnGhost} onClick={reset}>
            Use the built-in prompt
          </button>
        )
      }
    >
      <label className="block text-sm">
        <span className={`mb-1 block ${muted}`}>System prompt</span>
        <textarea rows={4} className={`${field} font-mono text-xs`} value={system_prompt} onChange={(e) => change({ system_prompt: e.target.value })} />
      </label>
      <label className="block text-sm">
        <span className={`mb-1 block ${muted}`}>User template</span>
        <textarea rows={6} className={`${field} font-mono text-xs`} value={user_template} onChange={(e) => change({ user_template: e.target.value })} />
      </label>
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
    </SaveForm>
  );
}

export function PromptsPanel() {
  const prompts = useLoaded(loadPrompts);
  const [task, setTask] = useState<TaskType>("reply_drafting");
  const prompt = prompts.value?.find((other) => other.task_type === task);
  return (
    <section className={panel} aria-labelledby="prompt-h">
      <h2 id="prompt-h" className={panelTitle}>
        AI prompts
      </h2>
      <p className={`mt-1 text-sm ${muted}`}>What the app tells the AI for each task. The app always adds the safety rules, the output format and the post.</p>
      <div className="mt-3 space-y-4">
        {!prompts.value && <NotRead what="the AI prompts" {...prompts} rows={1} />}
        {prompts.value && (
          <label className="block text-sm">
            <span className={`mb-1 block ${muted}`}>Task</span>
            <select
              className={field}
              value={task}
              onChange={(e) => {
                const next = TASK_METAS.find(({ id }) => id === e.target.value);
                if (next) setTask(next.id);
              }}
            >
              {TASK_METAS.map(({ id, label }) => (
                <option key={id} value={id}>
                  {label}
                </option>
              ))}
            </select>
          </label>
        )}
        {prompt && <PromptForm key={task} prompt={prompt} onChanged={prompts.reload} />}
      </div>
    </section>
  );
}
