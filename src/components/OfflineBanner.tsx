import { Notice } from "./ui";

export function OfflineBanner({ offline, text = "You are offline. You can write, but not post." }: { offline: boolean; text?: string }) {
  return offline && <Notice tone="warn">{text}</Notice>;
}
