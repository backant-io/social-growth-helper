import { inTauri } from "./api";
import type { GrowthApi } from "./growth";
import { createMockGrowth } from "./growthMock";

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));
  }
}

const tauriGrowth: GrowthApi = {
  settings: () => call("growth_get_settings"),
  saveSettings: (settings) => call("growth_save_settings", { settings }),
  firstHour: () => call("growth_first_hour_list"),
  firstHourCheck: () => call("growth_first_hour_check"),
  watchLink: (url) => call("growth_first_hour_watch_link", { url }),
  unwatchPost: (id) => call("growth_first_hour_unwatch", { id }),
  openReplyDraft: (observedId) => call("growth_first_hour_open_draft", { observedId }),
  skipReply: (observedId, skipped) => call("growth_first_hour_skip", { observedId, skipped }),
  profiles: () => call("growth_profiles"),
  addNiche: (topic) => call("growth_add_niche", { topic }),
  watchProfile: (handle) => call("growth_profile_watch", { handle }),
  unwatchProfile: (id) => call("growth_profile_unwatch", { id }),
  dismissProfile: (handle) => call("growth_profile_dismiss", { handle }),
  follow: (handle, undo) => call("growth_profile_follow", { handle, undo }),
  analysis: (handle) => call("growth_profile_analysis", { handle }),
  readProfile: (handle) => call("growth_profile_read", { handle }),
  postCandidate: (handle, postId) => call("growth_profile_post_candidate", { handle, postId }),
  libraryList: (query) => call("growth_library_list", { query: query ?? null }),
  librarySave: (item) => call("growth_library_save", { item }),
  libraryUnsave: (id) => call("growth_library_unsave", { id }),
  librarySearch: (query, exclude) => call("growth_library_search", { query, exclude: exclude ?? null }),
  libraryPicked: (refresh) => call("growth_library_picked", { refresh: refresh ?? null }),
  libraryCandidate: (item) => call("growth_library_candidate", { item }),
  whatWorked: () => call("growth_what_worked"),
  ownPostCandidate: (postId) => call("growth_own_post_candidate", { postId }),
};

let mockInstance: GrowthApi | null = null;

export function growthApi(): GrowthApi {
  if (inTauri()) return tauriGrowth;
  mockInstance ??= createMockGrowth();
  return mockInstance;
}
