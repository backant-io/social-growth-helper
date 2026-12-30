import type { Loaded } from "../lib/useLoaded";
import { ActionNotice, btn, LoadingBlock } from "./ui";

interface Failure {
  what: string;
  error: string;
  reload: () => unknown;
}

export function ReadFailure({ what, error, reload }: Failure) {
  return (
    <ActionNotice
      tone="error"
      action={
        <button type="button" className={btn} onClick={() => void reload()}>
          Try again
        </button>
      }
    >
      <span title={error}>The app could not read {what}.</span>
    </ActionNotice>
  );
}

export function NotRead({ what, error, reload, rows }: { what: string; rows?: number } & Pick<Loaded<unknown>, "error" | "reload">) {
  return error ? <ReadFailure what={what} error={error} reload={reload} /> : <LoadingBlock label={`Loading ${what}`} rows={rows} />;
}
