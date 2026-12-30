import { useState, type ReactNode } from "react";
import { ModelPicker, type ModelSelection } from "../components/ModelPicker";
import { saveRouteSelection } from "../components/modelRoute";
import { SaveForm } from "../components/SaveForm";
import { btn, btnGhost, btnPrimary, danger, input, muted } from "../components/ui";
import { api } from "../lib/api";
import { parseLlmError } from "../lib/errors";
import { modelLabel } from "../lib/modelCatalog";
import { autoAssignDefaults, commonRoute, connectedProviders, hasLiveCatalog, recommendRoutes, recommendedModel, refreshLiveModels, routesForAll } from "../lib/modelDefaults";
import type { ClaudeCliDetection, DevicePollOutcome, XaiDeviceChallenge } from "../lib/providerSignIn";
import type { ProviderAccountView, ProviderHealth, ProviderType, TaskModelRoute, TaskType } from "../lib/types";
import { TASK_METAS } from "../lib/types";
import { storeEdits, unsaved, useEdits, useUnsaved, type Edits } from "../lib/unsaved";

interface Props {
  providers: ProviderAccountView[];
  routes: TaskModelRoute[];
  offline: boolean;
  onChanged: () => Promise<void>;
  /** Setup wizard: only the provider list and the default model. */
  compact?: boolean;
}

export async function loadModels(): Promise<Pick<Props, "providers" | "routes">> {
  const [providers, routes] = await Promise.all([api.llmListProviders(), api.llmListTaskRoutes()]);
  return { providers, routes };
}

interface ProviderDef {
  type: ProviderType;
  name: string;
  tagline: string;
  lane: string;
}

const PRIMARY: ProviderDef[] = [
  { type: "anthropic_api", name: "Anthropic", tagline: "Claude through an API key", lane: "API key" },
  { type: "claude_cli", name: "Claude Code", tagline: "Your local claude login, no key needed", lane: "Subscription" },
  { type: "xai_api", name: "xAI", tagline: "Grok through an API key", lane: "API key" },
  { type: "xai_oauth", name: "SuperGrok", tagline: "Sign in with your SuperGrok account", lane: "Subscription" },
  { type: "openai_compatible", name: "Custom server", tagline: "Any OpenAI-compatible API: local models or your own gateway", lane: "Custom" },
];
const EXPERIMENTAL: ProviderDef = { type: "grok_web", name: "Grok in your X window", tagline: "Experimental, text only, slower", lane: "Subscription" };

const STATUS: Record<ProviderHealth, string> = {
  connected: "Connected",
  needs_login: "Needs login",
  expired: "Expired",
  offline: "Offline",
  error: "Error",
  disconnected: "Not connected",
  needs_key: "Needs your key or login again",
};

function Dot({ status }: { status: ProviderHealth | "none" }) {
  const tone = status === "connected" ? "bg-emerald-600" : status === "none" ? "bg-zinc-300 dark:bg-zinc-700" : "bg-amber-500";
  return <span aria-hidden="true" className={`h-2 w-2 shrink-0 rounded-full ${tone}`} />;
}

export function ClaudeCliStatus({ detection }: { detection: ClaudeCliDetection }) {
  return (
    <p className={`text-xs ${muted}`}>
      {detection.state === "missing" ? detection.auth_detail : `Found ${detection.binary_path} (${detection.version ?? "unknown version"}). ${detection.auth_detail}`}
    </p>
  );
}

const XAI_SIGN_IN: Record<DevicePollOutcome["state"], string> = {
  authorized: "Signed in.",
  pending: "Still waiting for approval in your browser.",
  expired: "Sign-in expired. Start again.",
  denied: "Sign-in denied. Start again.",
};

export function XaiSignInStatus({ outcome }: { outcome: DevicePollOutcome }) {
  return <p className={`text-xs ${muted}`}>{XAI_SIGN_IN[outcome.state]}</p>;
}

function KeyForm({ label, placeholder, stored, disabled, onSave }: { label: string; placeholder: string; stored: boolean; disabled: boolean; onSave: (key: string) => Promise<void> }) {
  const [key, setKey] = useState("");
  return (
    <div className="flex flex-wrap gap-2">
      <input type="password" aria-label={label} className={`${input} min-w-[16rem] flex-1`} placeholder={stored ? "Key saved in app data. Paste a new one to replace it." : placeholder} value={key} onChange={(e) => setKey(e.target.value)} />
      <button
        type="button"
        className={btnPrimary}
        disabled={disabled || key.trim().length < 8}
        onClick={() => void onSave(key)}
      >
        Connect
      </button>
    </div>
  );
}

interface ServerInput {
  address: string;
  models: string;
}

const typedServer = unsaved<ServerInput>();

function ServerForm({ acct, disabled, onConnect }: { acct: ProviderAccountView | undefined; disabled: boolean; onConnect: (work: () => Promise<ProviderAccountView>) => Promise<void> }) {
  const typed = useUnsaved(typedServer);
  const [key, setKey] = useState("");
  const shown = typed ?? { address: acct?.config.endpoint_override ?? "", models: "" };
  const edit = (part: Partial<ServerInput>) => typedServer.write({ ...shown, ...part });
  const save = async () => {
    const models = shown.models.split(",").map((id) => id.trim()).filter(Boolean);
    const account = await api.llmConnectOpenaiCompatible(null, shown.address.trim(), key.trim() || null, models);
    if (account.status === "connected") typedServer.settle(typed);
    return account;
  };
  return (
    <div className="flex flex-wrap gap-2">
      <input aria-label="Server URL" className={`${input} min-w-[14rem] flex-1`} placeholder="http://127.0.0.1:18080/v1" value={shown.address} onChange={(e) => edit({ address: e.target.value })} />
      <input type="password" aria-label="API key (optional)" className={`${input} min-w-[12rem] flex-1`} placeholder={acct?.has_secret ? "Key saved. Paste a new one to replace it." : "Optional API key"} value={key} onChange={(e) => setKey(e.target.value)} />
      <input aria-label="Model IDs" className={`${input} min-w-[12rem] flex-1`} placeholder="Optional model IDs" value={shown.models} onChange={(e) => edit({ models: e.target.value })} />
      <button type="button" className={btnPrimary} disabled={disabled || !shown.address.trim()} onClick={() => void onConnect(save)}>
        {acct ? "Save" : "Connect"}
      </button>
    </div>
  );
}

function statusOf({ status, provider_type, models }: ProviderAccountView): string {
  if (status === "needs_key" && provider_type === "openai_compatible") return "Needs its address again";
  return `${STATUS[status]}${models.length ? ` / ${models.length} models` : ""}`;
}

function ProviderRow({
  def,
  acct,
  open,
  onToggle,
  children,
}: {
  def: ProviderDef;
  acct: ProviderAccountView | undefined;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  const status = acct?.status ?? "none";
  return (
    <li className="border-b border-zinc-200 py-3 dark:border-zinc-800">
      <button type="button" onClick={onToggle} aria-expanded={open} className="flex w-full items-center gap-3 text-left">
        <Dot status={status} />
        <span className="min-w-0 flex-1">
          <span className="block text-sm font-medium">
            {def.name} <span className="eyebrow ml-1.5 align-middle">{def.lane}</span>
          </span>
          <span className={`block text-xs ${muted}`}>{acct ? statusOf(acct) : def.tagline}</span>
        </span>
        <span className={btn}>{open ? "Close" : acct ? "Manage" : "Connect"}</span>
      </button>
      {open && <div className="mt-3 space-y-3 pl-5">{children}</div>}
    </li>
  );
}

type Place = ProviderType | "defaults";

const typedCliPath = unsaved<string>();

function Failed({ reason }: { reason: string }) {
  return (
    <p role="alert" className={`text-sm ${danger}`}>
      {reason}
    </p>
  );
}

type Outcome = { place: Place } & ({ kind: "done"; text: string } | { kind: "failed"; reason: string });

function Result({ of }: { of: Outcome }) {
  if (of.kind === "failed") return <Failed reason={of.reason} />;
  return (
    <p role="status" className="text-sm text-emerald-700 dark:text-emerald-400">
      {of.text}
    </p>
  );
}

export function ModelsPanel({ providers, routes, offline, onChanged, compact }: Props) {
  const [open, setOpen] = useState<ProviderType | null>(null);
  const [isBusy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const cliPath = useUnsaved(typedCliPath) ?? "";
  const [cliDetect, setCliDetect] = useState<ClaudeCliDetection | null>(null);
  const [challenge, setChallenge] = useState<XaiDeviceChallenge | null>(null);
  const [signIn, setSignIn] = useState<DevicePollOutcome | null>(null);
  const [showAll, setShowAll] = useState(false);

  const find = (t: ProviderType) => providers.find((p) => p.provider_type === t);
  const connected = connectedProviders(providers);

  const assignDefaults = async (provider: string): Promise<string> => {
    const r = await autoAssignDefaults(provider);
    setOpen(null);
    if (r.assigned === 0) return "Connected. Models refreshed from the provider.";
    return `Ready. ${r.label ?? "A default model"} is now used for ${r.assigned} task${r.assigned === 1 ? "" : "s"}. Change it below any time.`;
  };

  const run = async (place: Place, fn: () => Promise<string | void>) => {
    setBusy(true);
    setOutcome(null);
    try {
      const text = await fn();
      if (text) setOutcome({ place, kind: "done", text });
      await onChanged();
    } catch (e) {
      setOutcome({ place, kind: "failed", reason: parseLlmError(e).message });
    } finally {
      setBusy(false);
    }
  };

  const connect = (place: ProviderType, work: () => Promise<ProviderAccountView>) =>
    run(place, async () => {
      const account = await work();
      if (account.status === "connected") return assignDefaults(account.provider_type);
    });

  const connectedControls = (acct: ProviderAccountView) => (
    <div className="flex flex-wrap items-center gap-2">
      <button type="button" className={btn} disabled={offline || isBusy} onClick={() => run(acct.provider_type, async () => void (await api.llmHealthCheckProvider(acct.id)))}>
        Check connection
      </button>
      <button type="button" className={btnGhost} disabled={isBusy} onClick={() => run(acct.provider_type, () => api.llmDisconnectProvider(acct.id))}>
        Disconnect
      </button>
    </div>
  );

  const toggle = (type: ProviderType) => {
    setOutcome(null);
    setOpen(open === type ? null : type);
  };

  const rowFor = (def: ProviderDef) => {
    const acct = find(def.type);
    return (
      <ProviderRow key={def.type} def={def} acct={acct} open={open === def.type} onToggle={() => toggle(def.type)}>
        {def.type === "anthropic_api" && (
          <KeyForm label="Anthropic API key" placeholder="sk-ant-..." stored={!!acct?.has_secret} disabled={offline || isBusy} onSave={(k) => connect(def.type, () => api.llmSaveApiKeyProvider("anthropic_api", null, k))} />
        )}
        {def.type === "xai_api" && (
          <KeyForm label="xAI API key" placeholder="xai-..." stored={!!acct?.has_secret} disabled={offline || isBusy} onSave={(k) => connect(def.type, () => api.llmSaveApiKeyProvider("xai_api", null, k))} />
        )}
        {def.type === "claude_cli" && (
          <>
            <p className={`text-xs ${muted}`}>
              Uses your own <code>claude</code> login with tools turned off. Personal use only. Never reads session tokens.
            </p>
            <div className="flex flex-wrap gap-2">
              <input aria-label="Claude binary override" className={`${input} min-w-[14rem] flex-1`} placeholder="Optional: path to the claude binary" value={cliPath} onChange={(e) => typedCliPath.write(e.target.value)} />
              <button type="button" className={btn} disabled={isBusy} onClick={() => run(def.type, async () => setCliDetect((await api.llmDetectClaudeCli(cliPath.trim() || null)).detection))}>
                Detect
              </button>
              <button type="button" className={btnPrimary} disabled={offline || isBusy} onClick={() => void connect(def.type, () => api.llmConnectClaudeCli(null, cliPath.trim() || null))}>
                Connect
              </button>
            </div>
            {cliDetect && <ClaudeCliStatus detection={cliDetect} />}
          </>
        )}
        {def.type === "xai_oauth" && (
          <>
            {!challenge ? (
              <button
                type="button"
                className={btnPrimary}
                disabled={offline || isBusy}
                onClick={() =>
                  run(def.type, async () => {
                    const ch = await api.llmXaiOAuthStart();
                    setChallenge(ch);
                    setSignIn(null);
                  })
                }
              >
                Start sign-in
              </button>
            ) : (
              <div className="space-y-2 text-sm">
                <p>
                  Open{" "}
                  <a href={challenge.verification_uri_complete ?? challenge.verification_uri} target="_blank" rel="noreferrer" className="underline">
                    {challenge.verification_uri}
                  </a>{" "}
                  and enter <code className="rounded bg-zinc-100 px-1.5 py-0.5 font-semibold dark:bg-zinc-800">{challenge.user_code}</code>
                </p>
                <button
                  type="button"
                  className={btnPrimary}
                  disabled={offline || isBusy}
                  onClick={() =>
                    run(def.type, async () => {
                      const { outcome, account } = await api.llmXaiOAuthPoll(challenge.token_endpoint, challenge.device_code, "https://api.x.ai/v1", null);
                      setSignIn(outcome);
                      if (outcome.state !== "pending") setChallenge(null);
                      if (account?.status === "connected") return assignDefaults(account.provider_type);
                    })
                  }
                >
                  I approved it
                </button>
              </div>
            )}
            {signIn && <XaiSignInStatus outcome={signIn} />}
          </>
        )}
        {def.type === "openai_compatible" && (
          <>
            <p className={`text-xs ${muted}`}>
              Any OpenAI-compatible server: Ollama, vLLM, llama.cpp, LM Studio, or your own gateway. Local servers need no API key. Put a comma between model IDs. Vision support depends on the server model.
            </p>
            <ServerForm acct={acct} disabled={offline || isBusy} onConnect={(work) => connect(def.type, work)} />
          </>
        )}
        {def.type === "grok_web" && (
          <>
            <p className={`text-xs ${muted}`}>Drives x.com/i/grok inside your X window. Fragile; prefer an API key or sign-in.</p>
            <button type="button" className={btn} disabled={offline || isBusy} onClick={() => void connect(def.type, () => api.llmConnectGrokWeb(null))}>
              {acct ? "Re-check" : "Enable"}
            </button>
          </>
        )}
        {acct && connectedControls(acct)}
        {outcome?.place === def.type ? <Result of={outcome} /> : acct?.last_error && <Failed reason={acct.last_error} />}
      </ProviderRow>
    );
  };

  const shared = commonRoute(routes);
  const sharedSel: ModelSelection = shared ? { providerAccountId: shared.providerAccountId, modelId: shared.modelId } : { providerAccountId: null, modelId: null };
  const anyUnset = routes.some((r) => !r.provider_account_id || !r.model_id);

  const applyToAll = async (sel: ModelSelection) => {
    const account = providers.find((p) => p.id === sel.providerAccountId);
    const model = account?.models.find((m) => m.id === sel.modelId);
    if (!account || !model) return;
    await run("defaults", async () => {
      for (const patch of routesForAll(account, model, routes)) await api.llmSaveTaskRoute(patch);
      return `${account.label} · ${modelLabel(model)} is now the default for every task.`;
    });
  };

  const useRecommended = () =>
    run("defaults", async () => {
      const patches = recommendRoutes(providers, routes.map((r) => ({ ...r, provider_account_id: null, model_id: null })));
      for (const p of patches) await api.llmSaveTaskRoute(p);
      return "Recommended models applied.";
    });

  const isAtTop = outcome !== null && outcome.place !== "defaults" && outcome.place !== open;
  const hasLiveModels = providers.some(hasLiveCatalog);

  return (
    <div className="flex flex-col gap-8">
      {isAtTop && (
        <div className="order-first">
          <Result of={outcome} />
        </div>
      )}

      <section aria-labelledby="prov-h">
        <h2 id="prov-h" className="eyebrow mb-1">
          {compact && connected.length === 0 ? "Pick one" : "Providers"}
        </h2>
        <ul className="border-t border-zinc-200 dark:border-zinc-800">
          {PRIMARY.map(rowFor)}
          {(showAll || find("grok_web")) && rowFor(EXPERIMENTAL)}
        </ul>
        {!showAll && !find("grok_web") && (
          <button type="button" className={`${btnGhost} mt-2`} onClick={() => setShowAll(true)}>
            Show experimental options
          </button>
        )}
      </section>

      {connected.length > 0 && (
        <section aria-labelledby="def-h" className={`space-y-3 ${compact ? "order-first" : ""}`}>
          <div className="flex flex-wrap items-end justify-between gap-2">
            <div>
              <h2 id="def-h" className="eyebrow mb-1">
                Default model
              </h2>
              <p className={`text-sm ${muted}`}>Used for every task unless you pick another below. Sensible defaults are already chosen.</p>
            </div>
            <div className="flex gap-2">
              {hasLiveModels && (
                <button type="button" className={btn} disabled={offline || isBusy} onClick={() => run("defaults", async () => {
                  const res = await refreshLiveModels(providers);
                  const n = Object.values(res.fetched).reduce((a, b) => a + b, 0);
                  const failed = Object.values(res.errors)[0];
                  if (failed) throw new Error(failed);
                  return `Fetched ${n} models from your provider APIs.`;
                })}>
                  Fetch live models
                </button>
              )}
              {(anyUnset || !compact) && (
                <button type="button" className={btnGhost} disabled={isBusy} onClick={() => void useRecommended()}>
                  Use recommended
                </button>
              )}
            </div>
          </div>
          <ModelPicker providers={connected} value={sharedSel} allowUnset={!shared} unsetLabel="Choose a model" ariaLabel="Default model" onChange={(sel) => void applyToAll(sel)} onProvidersUpdated={onChanged} />
          {outcome?.place === "defaults" && <Result of={outcome} />}
        </section>
      )}

      {!compact && connected.length > 0 && <TaskModels providers={connected} routes={routes} onChanged={onChanged} />}
    </div>
  );
}

function TaskModels({ providers, routes, onChanged }: { providers: ProviderAccountView[]; routes: TaskModelRoute[]; onChanged: () => Promise<void> }) {
  const [failure, setFailure] = useState<{ task: TaskType; reason: string } | null>(null);
  const [saving, setSaving] = useState<TaskType | null>(null);

  const change = async (route: TaskModelRoute, sel: ModelSelection) => {
    setSaving(route.task_type);
    setFailure(null);
    try {
      await saveRouteSelection(route.task_type, route, sel);
      await onChanged();
    } catch (e) {
      setFailure({ task: route.task_type, reason: parseLlmError(e).message });
    } finally {
      setSaving(null);
    }
  };

  return (
    <details className="group border-t border-zinc-200 pt-4 dark:border-zinc-800">
      <summary className="flex cursor-pointer list-none items-center justify-between text-sm font-medium">
        <span>Choose a model per task</span>
        <span className="text-xs text-zinc-500 group-open:hidden">Optional</span>
      </summary>
      <ul className="mt-3 divide-y divide-zinc-200 dark:divide-zinc-800">
        {TASK_METAS.map((meta) => {
          const r = routes.find((x) => x.task_type === meta.id);
          if (!r) return null;
          const rec = recommendedModel(meta.id, providers);
          return (
            <li key={meta.id} className="grid gap-2 py-3 md:grid-cols-[1fr_auto] md:items-center">
              <div className="min-w-0">
                <div className="text-sm font-medium">
                  {meta.label}
                  {meta.requiresVision && <span className="eyebrow ml-2 align-middle">Vision</span>}
                </div>
                <div className={`text-xs ${muted}`}>{meta.description}</div>
                {(!r.provider_account_id || !r.model_id) && rec && <div className="text-xs text-zinc-500">Suggested: {rec.account.label} · {modelLabel(rec.model)}</div>}
              </div>
              <ModelPicker
                providers={providers}
                value={{ providerAccountId: r.provider_account_id, modelId: r.model_id }}
                requireVision={meta.requiresVision}
                compact
                ariaLabel={`Model for ${meta.label}`}
                onProvidersUpdated={onChanged}
                onChange={(sel) => void change(r, sel)}
              />
              {saving === meta.id && <span className="text-xs text-zinc-500">Saving...</span>}
              {failure?.task === meta.id && <Failed reason={failure.reason} />}
            </li>
          );
        })}
      </ul>
      <AdvancedRoutes routes={routes} providers={providers} onChanged={onChanged} />
    </details>
  );
}

const ADVANCED = TASK_METAS.map((meta) => ({ ...meta, typed: unsaved<Edits<TaskModelRoute>>() }));

function AdvancedRoute({ task: { id, label, requiresVision, typed }, stored, providers, onChanged }: { task: (typeof ADVANCED)[number]; stored: TaskModelRoute; providers: ProviderAccountView[]; onChanged: () => Promise<void> }) {
  const { value, isChanged, edit } = useEdits(stored, typed);
  const route = value ?? stored;
  const load = async () => (await api.llmListTaskRoutes()).find(({ task_type }) => task_type === id) ?? stored;
  const save = () =>
    storeEdits(typed, load, async ({ updated_at: _updated, ...next }) => {
      const saved = await api.llmSaveTaskRoute(next);
      await onChanged();
      return saved;
    });
  return (
    <li className="border-t border-zinc-200 pt-3 text-xs dark:border-zinc-800">
      <SaveForm label="Save" isChanged={isChanged} onSave={save}>
        <div className="text-sm font-medium">{label}</div>
        <div className="flex flex-wrap items-center gap-3">
          <label className="flex items-center gap-1.5">
            <span className="text-zinc-500">Reasoning</span>
            <select className={input} value={route.reasoning_effort ?? ""} onChange={(e) => edit({ reasoning_effort: e.target.value || null })}>
              <option value="">Default</option>
              <option value="low">low</option>
              <option value="medium">medium</option>
              <option value="high">high</option>
            </select>
          </label>
          <label className="flex items-center gap-1.5">
            <span className="text-zinc-500">Temp</span>
            <input type="number" step="0.1" min="0" max="2" className={`${input} w-20`} placeholder="0.7" value={route.temperature ?? ""} onChange={(e) => edit({ temperature: e.target.value === "" ? null : Number(e.target.value) })} />
          </label>
          <label className="flex items-center gap-1.5">
            <span className="text-zinc-500">Max calls / hr</span>
            <input type="number" min="1" max="10000" className={`${input} w-24`} placeholder="No cap" value={route.max_calls_per_hour ?? ""} onChange={(e) => edit({ max_calls_per_hour: e.target.value === "" ? null : Number(e.target.value) })} />
          </label>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-zinc-500">Fallback</span>
          <ModelPicker
            providers={providers}
            value={{ providerAccountId: route.fallback_account_id, modelId: route.fallback_model_id }}
            requireVision={requiresVision}
            unsetLabel="Next connected model"
            compact
            ariaLabel={`Fallback model for ${label}`}
            onChange={(sel) => edit({ fallback_account_id: sel.providerAccountId, fallback_model_id: sel.modelId })}
          />
        </div>
      </SaveForm>
    </li>
  );
}

function AdvancedRoutes({ routes, providers, onChanged }: { routes: TaskModelRoute[]; providers: ProviderAccountView[]; onChanged: () => Promise<void> }) {
  return (
    <details className="mt-4">
      <summary className="cursor-pointer text-xs text-zinc-500 hover:text-zinc-950 dark:hover:text-zinc-50">Advanced: fallbacks, reasoning, temperature, call limits</summary>
      <p className={`mt-2 text-xs ${muted}`}>When a model fails, the next connected model does the work. A subscription or a server in your own network never changes to an API key or to a server on the internet, which can cost money for each request, unless you set it as the fallback here.</p>
      <ul className="mt-2 space-y-4">
        {ADVANCED.map((task) => {
          const stored = routes.find(({ task_type }) => task_type === task.id);
          return stored && <AdvancedRoute key={task.id} task={task} stored={stored} providers={providers} onChanged={onChanged} />;
        })}
      </ul>
    </details>
  );
}
