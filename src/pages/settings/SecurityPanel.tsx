import { ReadFailure } from "../../components/ReadFailure";
import { ActionNotice, btn, panel, panelTitle } from "../../components/ui";
import { api } from "../../lib/api";
import { useLoaded } from "../../lib/useLoaded";

const loadStatus = () => api.secretsStatus();

export function SecurityPanel() {
  const { value: status, error, reload } = useLoaded(loadStatus);
  const isHealthy = status?.available && !status.issue;
  if (!error && (!status || isHealthy)) return null;
  return (
    <section className={panel} aria-labelledby="sec-h">
      <h2 id="sec-h" className={panelTitle}>
        Security
      </h2>
      <div className="mt-3 space-y-3">
        {error && <ReadFailure what="the state of the key storage" error={error} reload={reload} />}
        {status && !isHealthy && (
          <ActionNotice
            tone="error"
            action={
              <button type="button" className={btn} onClick={() => void reload()}>
                Check again
              </button>
            }
          >
            The app cannot store your keys. {status.issue}
          </ActionNotice>
        )}
      </div>
    </section>
  );
}
