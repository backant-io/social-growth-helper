import { act, useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import type { ProviderAccountView } from "../lib/types";
import { clearScreen, find, press, show, type } from "../test/screen";
import { ModelsPanel } from "./ModelsPanel";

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

function answerWith(command: "llmSaveApiKeyProvider" | "llmConnectClaudeCli" | "llmConnectGrokWeb", over: Pick<ProviderAccountView, "id" | "provider_type" | "status" | "last_error">) {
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

it("says that a connected account is ready", async () => {
  await show(<Panel />);
  await openRow("Claude through an API key");
  await type(find("textbox", "Anthropic API key"), "sk-ant-good-key");
  await press("button", "Connect", row("Anthropic"));
  expect(alerts()).toEqual([]);
  expect(text()).toContain("Ready.");
});
