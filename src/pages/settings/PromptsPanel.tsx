import { useState } from "react";
import { NotRead } from "../../components/ReadFailure";
import { SaveForm } from "../../components/SaveForm";
import { btnGhost, danger, field, muted, panel, panelTitle } from "../../components/ui";
import { api } from "../../lib/api";
import { errorText } from "../../lib/errors";
import { TASK_METAS, type PromptTemplate, type TaskType } from "../../lib/types";
import { unsaved, useSetting, type Edits } from "../../lib/unsaved";

async function loadPrompt(task: TaskType): Promise<PromptTemplate> {
  const prompt = (await api.llmListPrompts()).find(({ task_type }) => task_type === task);
  if (!prompt) throw new Error(`There is no prompt for ${task}.`);
  return prompt;
}

const PROMPTS = TASK_METAS.map(({ id, label }) => ({ id, label, load: () => loadPrompt(id), typed: unsaved<Edits<PromptTemplate>>() }));

function PromptForm({ task: { id, load, typed } }: { task: (typeof PROMPTS)[number] }) {
  const prompt = useSetting(load, typed);
  const [error, setError] = useState<string | null>(null);
  if (!prompt.value) return <NotRead what="the AI prompts" {...prompt} rows={1} />;
  const { system_prompt, user_template, is_override } = prompt.value;
  const reset = () => {
    setError(null);
    prompt.replace(() => api.llmResetPrompt(id)).catch((e: unknown) => setError(errorText(e)));
  };
  return (
    <SaveForm
      label="Save prompt"
      onSave={() => prompt.save((next) => api.llmSavePromptOverride(id, next.system_prompt, next.user_template))}
      isChanged={prompt.isChanged}
      actions={
        is_override && (
          <button type="button" className={btnGhost} onClick={reset}>
            Use the built-in prompt
          </button>
        )
      }
    >
      <label className="block text-sm">
        <span className={`mb-1 block ${muted}`}>System prompt</span>
        <textarea rows={4} className={`${field} font-mono text-xs`} value={system_prompt} onChange={(e) => prompt.edit({ system_prompt: e.target.value })} />
      </label>
      <label className="block text-sm">
        <span className={`mb-1 block ${muted}`}>User template</span>
        <textarea rows={6} className={`${field} font-mono text-xs`} value={user_template} onChange={(e) => prompt.edit({ user_template: e.target.value })} />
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
  const [taskId, setTaskId] = useState<string>("reply_drafting");
  const task = PROMPTS.find(({ id }) => id === taskId);
  return (
    <section className={panel} aria-labelledby="prompt-h">
      <h2 id="prompt-h" className={panelTitle}>
        AI prompts
      </h2>
      <p className={`mt-1 text-sm ${muted}`}>What the app tells the AI for each task. The app always adds the safety rules, the output format and the post.</p>
      <div className="mt-3 space-y-4">
        <label className="block text-sm">
          <span className={`mb-1 block ${muted}`}>Task</span>
          <select className={field} value={taskId} onChange={(e) => setTaskId(e.target.value)}>
            {PROMPTS.map(({ id, label }) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
        {task && <PromptForm key={taskId} task={task} />}
      </div>
    </section>
  );
}
