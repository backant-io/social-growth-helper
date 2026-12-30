import { act, useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import type { ProviderAccountView, TaskType } from "../lib/types";
import { useLoaded } from "../lib/useLoaded";
import { clearElementsOnly, clearScreen, find, press, show, type } from "../test/screen";
import { loadModels, ModelsPanel } from "./ModelsPanel";

const REJECTED = "Anthropic API key was rejected (HTTP 401/403)";
const text = () => document.body.textContent ?? "";
const alerts = () => [...document.querySelectorAll("[role=alert]")].map((alert) => alert.textContent);
const row = (name: string) => [...document.querySelectorAll("li")].find((item) => item.textContent?.includes(name)) ?? document;

function Panel() {
  const [providers, setProviders] = useState<ProviderAccountView[]>([]);
  return <ModelsPanel compact providers={providers} routes={[]} offline={false} onChanged={async () => setProviders(await api.llmListProviders())} />;
}

async function openRow(name: string) {
  await act(async () => row(name).querySelector("button")?.click());
}

function answerWith(command: "llmSaveApiKeyProvider" | "llmConnectClaudeCli" | "llmConnectGrokWeb" | "llmConnectOpenaiCompatible", over: Pick<ProviderAccountView, "id" | "provider_type" | "status" | "last_error">) {
  const account: ProviderAccountView = { label: over.id, billing_lane: "api", last_verified_at: null, has_secret: true, config: { custom_models: [], endpoint_override: null, cli_binary_path: null }, models: [], personal_use_notice: null, ...over };
  vi.spyOn(api, command).mockResolvedValue(account);
  vi.spyOn(api, "llmListProviders").mockResolvedValue([account]);
}

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
});

describe("a connection that does not work", () => {
  it("shows the reason for a rejected key one time, and keeps the row and the key", async () => {
    answerWith("llmSaveApiKeyProvider", { id: "anthropic_api", provider_type: "anthropic_api", status: "expired", last_error: REJECTED });
    await show(<Panel />);
    await openRow("Claude through an API key");
    await type(find("textbox", "Anthropic API key"), "sk-ant-wrong-key");
    await press("button", "Connect", row("Anthropic"));
    expect(alerts()).toEqual([REJECTED]);
    expect(text()).not.toMatch(/Ready|Connected\./);
    expect((find("textbox", "Anthropic API key") as HTMLInputElement).value).toBe("sk-ant-wrong-key");
  });

  it.each([
    ["Claude Code", "Connect", "llmConnectClaudeCli", { id: "claude_cli", provider_type: "claude_cli", status: "needs_login", last_error: "Run `claude login` in your terminal." }],
    ["Grok in your X window", "Enable", "llmConnectGrokWeb", { id: "grok_web", provider_type: "grok_web", status: "offline", last_error: "Open the X window first." }],
  ] as const)("shows the reason of %s", async (name, button, command, account) => {
    answerWith(command, account);
    await show(<Panel />);
    if (command === "llmConnectGrokWeb") await press("button", "Show experimental options");
    await openRow(name);
    const buttons = [...row(name).querySelectorAll("button")].filter((other) => other.textContent === button);
    await act(async () => buttons.at(-1)?.click());
    expect(alerts()).toEqual([account.last_error]);
    expect(text()).not.toContain("Connected.");
  });
});

describe("the own server of the user", () => {
  const ADDRESS = "http://192.168.1.20:8080/v1";
  const field = (name: string) => find("textbox", name) as HTMLInputElement;

  async function connectServer(models = "") {
    await openRow("Custom server");
    await type(field("Server URL"), ADDRESS);
    await type(field("Model IDs"), models);
    await press("button", "Connect", row("Any OpenAI-compatible server"));
  }

  it.each([
    ["does not answer", "offline", `No server answers at ${ADDRESS}. Start the server, or correct the address.`],
    ["has a wrong address", "disconnected", `There is no OpenAI-compatible API at ${ADDRESS}. Correct the address. It usually ends with /v1.`],
    ["has no models", "disconnected", `The server at ${ADDRESS} shows no models. Load a model on the server, or type the model IDs.`],
    ["refuses the key", "expired", `The server at ${ADDRESS} did not accept the API key (HTTP 401). Enter the correct key.`],
  ] as const)("says one time that it %s, is not green, and keeps what the user typed", async (_, status, last_error) => {
    answerWith("llmConnectOpenaiCompatible", { id: "openai_compatible", provider_type: "openai_compatible", status, last_error });
    const assign = vi.spyOn(api, "llmSaveTaskRoute");
    await show(<Panel />);
    await connectServer("qwen4");
    expect(alerts()).toEqual([last_error]);
    expect(text()).not.toMatch(/Ready|Connected/);
    expect(document.querySelector(".bg-emerald-600, [role=status]")).toBeNull();
    expect(assign).not.toHaveBeenCalled();
    await clearElementsOnly();
    await show(<Panel />);
    await openRow("Custom server");
    expect([field("Server URL").value, field("Model IDs").value]).toEqual([ADDRESS, "qwen4"]);
  });

  it("asks for its address again after an import", async () => {
    const last_error = "An import does not take the address of a server. Enter the address again.";
    answerWith("llmConnectOpenaiCompatible", { id: "openai_compatible", provider_type: "openai_compatible", status: "needs_key", last_error });
    const [account] = await api.llmListProviders();
    await show(<ModelsPanel compact providers={[account]} routes={[]} offline={false} onChanged={async () => undefined} />);
    expect(row("Custom server").textContent).toContain("Needs its address again");
    await openRow("Custom server");
    expect(alerts()).toEqual([last_error]);
    expect(field("Server URL").value).toBe("");
  });

  it("does the work after it connects, with the model that the user typed", async () => {
    await show(<Panel />);
    await connectServer(" qwen4 , ");
    expect(alerts()).toEqual([]);
    expect(text()).toContain("Ready. qwen4 is now used for 7 tasks.");
    expect((await api.llmListTaskRoutes()).every(({ model_id }) => model_id === "qwen4")).toBe(true);
    expect(text()).toContain("Fetch live models");
    await openRow("Custom server");
    expect([field("Server URL").value, field("Model IDs").value]).toEqual([ADDRESS, ""]);
    await type(field("Server URL"), "");
    expect(field("Server URL").value).toBe("");
  });
});

it("says that a connected account is ready", async () => {
  await show(<Panel />);
  await openRow("Claude through an API key");
  await type(find("textbox", "Anthropic API key"), "sk-ant-good-key");
  await press("button", "Connect", row("Anthropic"));
  expect(alerts()).toEqual([]);
  expect(text()).toContain("Ready.");
});

describe("a different action that fails", () => {
  function Connected() {
    const models = useLoaded(loadModels);
    return models.value && <ModelsPanel {...models.value} offline={false} onChanged={models.reload} />;
  }

  async function showConnected() {
    await api.llmSaveApiKeyProvider("anthropic_api", null, "sk-ant-good-key");
    await show(<Connected />);
  }

  async function route(task: TaskType) {
    const found = (await api.llmListTaskRoutes()).find(({ task_type }) => task_type === task);
    if (!found) throw new Error(`There is no route for ${task}.`);
    return found;
  }

  it("shows its reason near its button and not in the open row of a provider", async () => {
    await showConnected();
    await openRow("Grok through an API key");
    vi.spyOn(api, "llmSaveTaskRoute").mockRejectedValue(new Error("The default model was not saved."));
    await press("button", "Use recommended");
    expect(alerts()).toEqual(["The default model was not saved."]);
    expect(document.querySelector("[role=alert]")?.closest("section")?.textContent).toContain("Default model");
    vi.restoreAllMocks();
    await press("button", "Use recommended");
    expect(alerts()).toEqual([]);
    expect(document.querySelector("[role=status]")?.closest("section")?.textContent).toContain("Recommended models applied.");
  });

  it("shows the reason at the top when the row of the provider is closed", async () => {
    await showConnected();
    await openRow("Claude through an API key");
    let refuse = (_: Error) => undefined as void;
    vi.spyOn(api, "llmHealthCheckProvider").mockImplementation(() => new Promise((_, reject) => (refuse = reject)));
    await press("button", "Check connection");
    await openRow("Claude through an API key");
    await act(async () => refuse(new Error("The check did not end.")));
    expect(alerts()).toEqual(["The check did not end."]);
  });

  it("keeps the limits of a task that the user typed, and says next to the button what was saved", async () => {
    await showConnected();
    const limit = (task: string) => find("textbox", "Max calls / hr", [...document.querySelectorAll("details details li")].find((item) => item.textContent?.startsWith(task)));
    const save = (task: string) => limit(task).closest("form");
    await type(limit("Replies"), "20");
    await type(limit("Posts"), "5");
    await clearElementsOnly();
    await showConnected();
    expect(limit("Replies")).toHaveProperty("value", "20");
    await api.llmSaveTaskRoute({ ...(await route("reply_drafting")), temperature: 0.4 });
    await press("button", "Save", save("Replies") ?? undefined);
    expect(await route("reply_drafting")).toMatchObject({ max_calls_per_hour: 20, temperature: 0.4 });
    expect(save("Replies")?.textContent).toContain("Saved.");
    expect(limit("Posts")).toHaveProperty("value", "5");
    vi.spyOn(api, "llmSaveTaskRoute").mockRejectedValue(new Error("The limit is too high."));
    await press("button", "Save", save("Posts") ?? undefined);
    expect(save("Posts")?.textContent).toContain("Not saved: The limit is too high.");
  });
});
