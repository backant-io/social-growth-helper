import type { SyncStatus } from "./types";

export function blockedLine(status: SyncStatus | null | undefined): string | null {
  if (!status?.blocked) return null;
  return status.blocked === "logged_out" ? "Sign in to X to keep numbers updating." : "X needs a quick look before numbers can update.";
}
