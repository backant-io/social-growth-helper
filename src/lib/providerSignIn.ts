import type { ProviderAccountView } from "./types";

export interface ClaudeCliDetection {
  state: "missing" | "installed_logged_out" | "installed_ready" | "installed_unknown_auth";
  binary_path: string | null;
  version: string | null;
  supports_safe_mode: boolean;
  auth_detail: string;
  personal_use_notice: string;
}

export interface ClaudeCliDetectionResponse {
  detection: ClaudeCliDetection;
  personal_use_notice: string;
}

export interface XaiDeviceChallenge {
  device_code: string;
  user_code: string;
  verification_uri: string;
  verification_uri_complete: string | null;
  expires_in: number;
  interval: number;
  token_endpoint: string;
}

export type DevicePollOutcome =
  | { state: "pending"; slow_down: boolean }
  | { state: "authorized" }
  | { state: "expired" }
  | { state: "denied" };

export interface XaiOAuthPollResult {
  outcome: DevicePollOutcome;
  account: ProviderAccountView | null;
}
