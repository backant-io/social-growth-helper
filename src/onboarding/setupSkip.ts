import type { OnboardingStatus } from "../lib/types";
import type { WizardStep } from "./tourSteps";

const SKIPPED = "sgh.setup_skipped";
const STEP = "sgh.setup_step";

type StepKind = WizardStep["kind"];

const memory = new Map<string, string>();

function read(key: string): string | null {
  try {
    if (typeof localStorage !== "undefined" && typeof localStorage.getItem === "function") return localStorage.getItem(key);
  } catch {
    /* storage blocked: fall back to memory */
  }
  return memory.get(key) ?? null;
}

function write(key: string, value: string | null): void {
  try {
    if (typeof localStorage !== "undefined" && typeof localStorage.setItem === "function") {
      if (value === null) localStorage.removeItem(key);
      else localStorage.setItem(key, value);
      return;
    }
  } catch {
    /* storage blocked: fall back to memory */
  }
  if (value === null) memory.delete(key);
  else memory.set(key, value);
}

export function isSetupSkipped(): boolean {
  return read(SKIPPED) === "1";
}

export function markSetupSkipped(): void {
  write(SKIPPED, "1");
}

export function clearSetupSkipped(): void {
  write(SKIPPED, null);
}

export function setupStep(): string | null {
  return read(STEP);
}

export function keepSetupStep(kind: StepKind): void {
  write(STEP, kind === "tour" ? null : kind);
}

export function clearSetupStep(): void {
  write(STEP, null);
}

export function overlayAtStart({ rules, tour_completed }: OnboardingStatus): "setup" | "full" | "rules" | null {
  if (setupStep()) return "setup";
  if (isSetupSkipped()) return null;
  if (!tour_completed) return rules.acknowledged ? "setup" : "full";
  return rules.acknowledged ? null : "rules";
}

/**
 * Screens that need the rules acknowledgement stay locked until it is given, unless the user skipped
 * setup to look around. Skipping only unlocks the screens: the backend still refuses every action that
 * touches X until the rules are acknowledged, so a skipped setup cannot post or scout.
 */
export function isLocked(rulesAcknowledged: boolean, skipped: boolean): boolean {
  return !rulesAcknowledged && !skipped;
}

export function needsSetup(rulesAcknowledged: boolean): boolean {
  return !rulesAcknowledged;
}
