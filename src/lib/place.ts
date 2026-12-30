export type WriteTab = "write" | "queue" | "drafts";
export type InboxTab = "replies" | "messages";
export type DiscoverTab = "viral" | "library" | "profiles" | "research";
export type AnalyticsTab = "numbers" | "worked";
export type VoiceTab = "guide" | "replies" | "examples" | "suggestions";
export type SettingsTab = "general" | "models" | "activity" | "advanced";

export type Place =
  | { section: "today" }
  | { section: "scout"; setup: boolean }
  | { section: "write"; tab: WriteTab }
  | { section: "inbox"; tab: InboxTab }
  | { section: "discover"; tab: DiscoverTab }
  | { section: "analytics"; tab: AnalyticsTab }
  | { section: "voice"; tab: VoiceTab }
  | { section: "settings"; tab: SettingsTab };

export type SectionId = Place["section"];
export type Go = (place: Place) => void;

const HOME: Record<SectionId, Place> = {
  today: { section: "today" },
  scout: { section: "scout", setup: false },
  write: { section: "write", tab: "write" },
  inbox: { section: "inbox", tab: "replies" },
  discover: { section: "discover", tab: "viral" },
  analytics: { section: "analytics", tab: "numbers" },
  voice: { section: "voice", tab: "guide" },
  settings: { section: "settings", tab: "general" },
};

export function homeOf(section: SectionId): Place {
  return HOME[section];
}

function isSection(name: string): name is SectionId {
  return Object.hasOwn(HOME, name);
}

export function placeFromEvent(name: string): Place {
  if (name === "activity") return { section: "settings", tab: "activity" };
  if (name === "queue") return { section: "write", tab: "queue" };
  return isSection(name) ? homeOf(name) : HOME.today;
}
