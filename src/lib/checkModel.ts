import { api } from "./api";

export async function checkModel(accountId: string): Promise<void> {
  const { status, last_error } = await api.llmHealthCheckProvider(accountId);
  if (status !== "connected") throw new Error(last_error ?? "The AI does not answer.");
}
