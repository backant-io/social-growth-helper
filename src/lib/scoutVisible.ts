/** `app_settings` key mirrored from the Rust side (`SCOUT_VISIBLE_KEY`). */
export const SCOUT_VISIBLE_SETTING = "scout_visible_browser";

/** Stored value that opts Scout into the managed X window. Anything else (including unset) is background. */
export const SCOUT_VISIBLE_ON = "1";

/** Map a stored setting value to the Settings checkbox: on = visible window. */
export function scoutVisibleFromSetting(value: string | null | undefined): boolean {
  return value === SCOUT_VISIBLE_ON;
}

/** Encode the Settings checkbox for `app_settings`. Off stays an explicit `"0"` so the default stays background. */
export function scoutVisibleToSetting(visible: boolean): string {
  return visible ? SCOUT_VISIBLE_ON : "0";
}

/** Default Scout mode: background unless the user chose the visible window. */
export function scoutRunsInBackground(visible: boolean): boolean {
  return !visible;
}
