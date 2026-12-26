import { NotRead } from "../../components/ReadFailure";
import { muted, panel, panelTitle } from "../../components/ui";
import { api } from "../../lib/api";
import { TASK_METAS, type UsageDashboard } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";

const DAYS = 7;
const loadUsage = () => api.llmUsageDashboard(DAYS);
const taskName = (id: string) => TASK_METAS.find((task) => task.id === id)?.label ?? id;

function Usage({ use }: { use: UsageDashboard }) {
  const lastHour = use.hourly_counts.filter((hour) => hour.calls_last_hour > 0);
  return (
    <div className="mt-3 space-y-4 text-sm">
      <p>
        {use.total_calls.toLocaleString()} {use.total_calls === 1 ? "request" : "requests"}, {use.total_input_tokens.toLocaleString()} tokens sent, {use.total_output_tokens.toLocaleString()} tokens received
      </p>
      {lastHour.length > 0 && (
        <p className={muted}>
          In the last hour:{" "}
          {lastHour.map((hour) => `${taskName(hour.task_type)} ${hour.calls_last_hour}${hour.max_calls_per_hour === null ? "" : ` of ${hour.max_calls_per_hour}`}`).join(", ")}
        </p>
      )}
      <div className="overflow-x-auto">
        <table className="w-full text-left text-xs">
          <thead className={`border-b border-zinc-200 dark:border-zinc-800 ${muted}`}>
            <tr>
              <th className="py-1.5 pr-3">Task</th>
              <th className="py-1.5 pr-3">Model</th>
              <th className="py-1.5 pr-3">Requests</th>
              <th className="py-1.5 pr-3">Other model used</th>
              <th className="py-1.5 pr-3">Tokens</th>
              <th className="py-1.5">Average time</th>
            </tr>
          </thead>
          <tbody>
            {use.rows.map((row) => (
              <tr key={`${row.task_type}-${row.provider_type}-${row.model_id}`} className="border-b border-zinc-100 dark:border-zinc-900">
                <td className="py-1.5 pr-3">{taskName(row.task_type)}</td>
                <td className="py-1.5 pr-3 font-mono">{row.model_id}</td>
                <td className="py-1.5 pr-3">{row.successful_calls === row.total_calls ? row.total_calls : `${row.total_calls}, ${row.total_calls - row.successful_calls} failed`}</td>
                <td className="py-1.5 pr-3">{row.fallback_calls}</td>
                <td className="py-1.5 pr-3">{(row.input_tokens + row.output_tokens).toLocaleString()}</td>
                <td className="py-1.5">{(row.avg_latency_ms / 1000).toFixed(1)} s</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function UsagePanel() {
  const usage = useLoaded(loadUsage);
  return (
    <section className={panel} aria-labelledby="use-h">
      <h2 id="use-h" className={panelTitle}>
        AI use in the last {DAYS} days
      </h2>
      {!usage.value && (
        <div className="mt-3">
          <NotRead what="the AI use" {...usage} />
        </div>
      )}
      {usage.value?.total_calls === 0 && <p className={`mt-2 text-sm ${muted}`}>No AI requests yet.</p>}
      {usage.value && usage.value.total_calls > 0 && <Usage use={usage.value} />}
    </section>
  );
}
