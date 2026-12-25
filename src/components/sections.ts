import type { SectionId } from "../lib/place";

export interface Section {
  id: SectionId;
  label: string;
}

export const SECTIONS: Section[] = [
  { id: "today", label: "Today" },
  { id: "scout", label: "Scout" },
  { id: "write", label: "Write" },
  { id: "inbox", label: "Inbox" },
  { id: "discover", label: "Discover" },
  { id: "analytics", label: "Analytics" },
  { id: "voice", label: "Voice" },
  { id: "settings", label: "Settings" },
];
