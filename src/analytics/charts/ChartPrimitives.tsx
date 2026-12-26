import { useCallback, useState } from "react";
import { coveredNote, dayLabel, fieldLabel, formatField, measureLabel, sentenceCase, startOf, unitLabel, valueLabel } from "../labels";
import type { WidgetQueryResult, WidgetSpec } from "../types";

const SERIES_COLORS = [
  "var(--fg)",
  "var(--fg-faint)",
  "var(--line-strong)",
  "var(--fg-muted)",
  "var(--bg-inverse)",
  "var(--line)",
];

const AXIS_TEXT = "fill-zinc-500 text-xs";
const CHART_HEIGHT = 200;
const PAD = { left: 48, right: 16, top: 14, bottom: 26 };

function known(value: unknown): number | null {
  if (value === null || value === undefined || value === "") return null;
  const number = Number(value);
  return Number.isFinite(number) ? number : null;
}

function pickField(
  preferred: string | null | undefined,
  columns: string[],
  fallbackIndex: number,
): string {
  if (preferred && columns.includes(preferred)) return preferred;
  return columns[fallbackIndex] ?? columns[0] ?? "";
}

function EmptyChart({ message = "No data in this time window yet." }: { message?: string }) {
  return (
    <p className="py-6 text-sm text-zinc-500">{message}</p>
  );
}

function useWidth() {
  const [width, setWidth] = useState(560);
  const measure = useCallback((box: HTMLDivElement | null) => {
    if (!box || typeof ResizeObserver === "undefined") return;
    const fit = () => setWidth(Math.max(200, box.clientWidth));
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(box);
    return () => observer.disconnect();
  }, []);
  return { width, measure };
}

function Legend({ names, label }: { names: string[]; label: (name: string) => string }) {
  if (names.length < 2) return null;
  return (
    <div className="flex flex-wrap gap-3 text-xs text-zinc-600 dark:text-zinc-400">
      {names.map((name, index) => (
        <span key={name} className="inline-flex items-center gap-1.5">
          <span className="h-0.5 w-3" style={{ backgroundColor: SERIES_COLORS[index % SERIES_COLORS.length] }} />
          {label(name)}
        </span>
      ))}
    </div>
  );
}

function KpiChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  const valueField = pickField(spec.options.value_field, data.columns, data.columns.length - 1);
  const value = known(data.rows[0]?.[valueField]);
  return (
    <div>
      <div className="font-display text-3xl font-semibold tracking-tight text-zinc-950 dark:text-zinc-50">
        {formatField(spec, valueField, value)}
      </div>
      {value !== null && <p className="mt-1 text-xs text-zinc-500">{coveredNote(data.covers)}</p>}
    </div>
  );
}

const MAX_TICKS = 5;
const TICK_WIDTH = 72;
const DAY_MS = 86_400_000;

function ticksBetween(first: number, last: number, count: number): number[] {
  const days = Math.round((last - first) / DAY_MS);
  const steps = Math.min(count - 1, days);
  return steps < 1 ? [first] : Array.from({ length: steps + 1 }, (_, i) => first + Math.round((i * days) / steps) * DAY_MS);
}

function LineChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  const { width, measure } = useWidth();
  const xField = pickField(spec.options.x_field, data.columns, 0);
  const yField = pickField(spec.options.y_field, data.columns, data.columns.length - 1);
  const seriesField = spec.options.series_field && data.columns.includes(spec.options.series_field) ? spec.options.series_field : null;

  const labels = [...new Set(data.rows.map((row) => String(row[xField] ?? "")))];
  const isTime = labels.every((label) => startOf(label) !== null);
  const placeOf = (label: string) => (isTime ? startOf(label) : null) ?? labels.indexOf(label);
  const series = new Map<string, Map<string, number>>();
  for (const row of data.rows) {
    const y = known(row[yField]);
    if (y === null) continue;
    const name = seriesField ? String(row[seriesField] ?? "All") : "All";
    const points = series.get(name) ?? new Map<string, number>();
    const x = String(row[xField] ?? "");
    points.set(x, (points.get(x) ?? 0) + y);
    series.set(name, points);
  }
  if (series.size === 0) return <EmptyChart />;

  const names = [...series.keys()];
  const seriesLabel = (name: string) => (seriesField ? valueLabel(seriesField, name) : sentenceCase(measureLabel(spec, yField)));
  const places = names.flatMap((name) => [...(series.get(name) ?? new Map<string, number>()).keys()]).map(placeOf);
  const [first, last] = [Math.min(...places), Math.max(...places)];
  const yMax = Math.max(1, ...names.flatMap((name) => [...(series.get(name) ?? new Map<string, number>()).values()]));
  const plotW = width - PAD.left - PAD.right;
  const plotH = CHART_HEIGHT - PAD.top - PAD.bottom;
  const xPos = (place: number) => PAD.left + (last === first ? 0.5 : (place - first) / (last - first)) * plotW;
  const yPos = (value: number) => PAD.top + plotH - (value / yMax) * plotH;
  const tickCount = Math.max(2, Math.min(MAX_TICKS, Math.floor(plotW / TICK_WIDTH)));
  const ticks = isTime
    ? ticksBetween(first, last, tickCount).map((time) => ({ place: time, label: dayLabel(time) }))
    : labels.map((label, index) => ({ place: index, label: valueLabel(xField, label) })).filter((_, index) => index % Math.ceil(labels.length / tickCount) === 0);

  return (
    <div className="space-y-2">
      <div ref={measure} className="w-full overflow-hidden">
        <svg width={width} height={CHART_HEIGHT} className="block" role="img" aria-label={spec.title}>
          {[0, 0.5, 1].map((share) => (
            <g key={share}>
              <line x1={PAD.left} x2={width - PAD.right} y1={yPos(yMax * share)} y2={yPos(yMax * share)} className="stroke-zinc-200 dark:stroke-zinc-800" />
              <text x={PAD.left - 6} y={yPos(yMax * share) + 4} textAnchor="end" className={AXIS_TEXT}>
                {formatField(spec, yField, yMax * share)}
              </text>
            </g>
          ))}
          {names.map((name, index) => {
            const color = SERIES_COLORS[index % SERIES_COLORS.length];
            const points = [...(series.get(name) ?? new Map<string, number>())].map(([label, value]) => ({ label, value, x: xPos(placeOf(label)), y: yPos(value) })).sort((a, b) => a.x - b.x);
            return (
              <g key={name} data-series={name}>
                <polyline fill="none" stroke={color} strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" points={points.map((p) => `${p.x},${p.y}`).join(" ")} />
                {points.map((p) => (
                  <g key={p.label}>
                    <circle cx={p.x} cy={p.y} r={2.5} fill={color} />
                    <circle cx={p.x} cy={p.y} r={8} fill="transparent">
                      <title>{`${seriesLabel(name)}, ${valueLabel(xField, p.label)}: ${formatField(spec, yField, p.value)} ${unitLabel(spec, yField)}`}</title>
                    </circle>
                  </g>
                ))}
              </g>
            );
          })}
          {ticks.map(({ place, label }, index) => (
            <text key={label} x={xPos(place)} y={CHART_HEIGHT - 6} textAnchor={ticks.length === 1 ? "middle" : index === 0 ? "start" : index === ticks.length - 1 ? "end" : "middle"} className={AXIS_TEXT}>
              {label}
            </text>
          ))}
        </svg>
      </div>
      <Legend names={names} label={seriesLabel} />
    </div>
  );
}

function BarChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  if (data.rows.length === 0) return <EmptyChart />;
  const xField = pickField(spec.options.x_field, data.columns, 0);
  const yField = pickField(spec.options.y_field, data.columns, 1);
  const extraMetrics = data.columns.filter((c) => c !== xField && c !== yField).slice(0, 3);
  const maxVal = Math.max(1, ...data.rows.map((row) => known(row[yField]) ?? 0));
  const extraText = (row: Record<string, unknown>, field: string) => {
    if (known(row[field]) === null) return null;
    const unit = unitLabel(spec, field);
    return `${formatField(spec, field, row[field])} ${unit === "posts" && Number(row[field]) === 1 ? "post" : unit}`;
  };

  return (
    <ul className="space-y-4">
      {data.rows.map((row, idx) => {
        const value = known(row[yField]);
        const extras = extraMetrics.map((field) => extraText(row, field)).filter(Boolean);
        return (
          <li key={`${String(row[xField])}-${idx}`} className="space-y-1.5">
            <div className="flex items-baseline justify-between gap-3 text-sm">
              <span className="min-w-0 break-words">{valueLabel(xField, row[xField] ?? "Unknown")}</span>
              <span className="shrink-0 font-mono tabular-nums">{formatField(spec, yField, value)}</span>
            </div>
            <Bar share={(value ?? 0) / maxVal} />
            {extras.length > 0 && <p className="text-xs text-zinc-500">{extras.join(" · ")}</p>}
          </li>
        );
      })}
    </ul>
  );
}

function Bar({ share, centered }: { share: number; centered?: boolean }) {
  return (
    <div className="h-1 w-full overflow-hidden rounded-full bg-zinc-100 dark:bg-zinc-800">
      <div className={`h-full rounded-full bg-zinc-950 dark:bg-zinc-100 ${centered ? "mx-auto" : ""}`} style={{ width: share > 0 ? `${Math.max(2, Math.round(share * 100))}%` : 0 }} />
    </div>
  );
}

function StackedBarChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  if (data.rows.length === 0) return <EmptyChart />;
  const xField = pickField(spec.options.x_field, data.columns, 0);
  const seriesField = pickField(spec.options.series_field, data.columns, 1);
  const yField = pickField(spec.options.y_field, data.columns, data.columns.length - 1);

  const xValues = Array.from(new Set(data.rows.map((r) => String(r[xField] ?? ""))));
  const seriesNames = Array.from(new Set(data.rows.map((r) => String(r[seriesField] ?? "All"))));
  const sumOf = (rows: Array<Record<string, unknown>>) => {
    const values = rows.map((row) => known(row[yField])).filter((value) => value !== null);
    return values.length === 0 ? null : values.reduce((sum, value) => sum + value, 0);
  };
  const stacks = xValues.map((x) => {
    const rows = data.rows.filter((r) => String(r[xField] ?? "") === x);
    const parts = seriesNames.map((name) => ({ series: name, value: sumOf(rows.filter((r) => String(r[seriesField] ?? "All") === name)) }));
    return { x, parts, total: sumOf(rows) };
  });
  const maxTotal = Math.max(1, ...stacks.map((s) => s.total ?? 0));

  return (
    <div className="space-y-3">
      <div className="space-y-2">
        {stacks.map((stack) => (
          <div key={stack.x} className="space-y-1">
            <div className="flex justify-between text-xs">
              <span className="text-zinc-700 dark:text-zinc-300">{valueLabel(xField, stack.x)}</span>
              <span className="font-mono text-zinc-500">{formatField(spec, yField, stack.total)}</span>
            </div>
            <div className="flex h-1.5 w-full overflow-hidden rounded-full bg-zinc-100 dark:bg-zinc-800">
              {stack.parts.map((p, idx) =>
                p.value ? (
                  <div
                    key={p.series}
                    style={{ width: `${(p.value / maxTotal) * 100}%`, backgroundColor: SERIES_COLORS[idx % SERIES_COLORS.length] }}
                    title={`${valueLabel(xField, stack.x)} • ${valueLabel(seriesField, p.series)}: ${formatField(spec, yField, p.value)}`}
                  />
                ) : null,
              )}
            </div>
          </div>
        ))}
      </div>
      <Legend names={seriesNames} label={(name) => valueLabel(seriesField, name)} />
    </div>
  );
}

function HeatmapChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  if (data.rows.length === 0) return <EmptyChart />;
  const xField = pickField(spec.options.x_field, data.columns, 0);
  const yField = pickField(spec.options.y_field, data.columns, 1);
  const valueField = pickField(spec.options.value_field, data.columns, 2);

  const timingOrder = ["<15m", "15-60m", "1-3h", ">3h", "unknown"];
  const tierOrder = ["100k+", "10k-100k", "1k-10k", "<1k", "unknown"];

  const sortByOrder = (vals: string[], order: string[]) =>
    vals.sort((a, b) => {
      const ia = order.indexOf(a);
      const ib = order.indexOf(b);
      if (ia === -1 && ib === -1) return a.localeCompare(b);
      if (ia === -1) return 1;
      if (ib === -1) return -1;
      return ia - ib;
    });

  const xs = sortByOrder(Array.from(new Set(data.rows.map((r) => String(r[xField] ?? "unknown")))), timingOrder);
  const ys = sortByOrder(Array.from(new Set(data.rows.map((r) => String(r[yField] ?? "unknown")))), tierOrder);

  const grid = new Map(data.rows.map((r) => [`${String(r[yField] ?? "unknown")}\0${String(r[xField] ?? "unknown")}`, { value: known(r[valueField]), posts: known(r.posts) }]));
  const maxVal = Math.max(1, ...[...grid.values()].map((cell) => cell.value ?? 0));

  return (
    <div className="overflow-x-auto">
      <table className="w-full border-separate border-spacing-1 text-xs">
        <thead>
          <tr>
            <td />
            <th colSpan={xs.length} className="px-1.5 text-center font-normal text-zinc-500">{sentenceCase(fieldLabel(xField))}</th>
          </tr>
          <tr>
            <th className="text-left font-normal text-zinc-500 px-1.5 py-1">{sentenceCase(fieldLabel(yField))}</th>
            {xs.map((x) => (
              <th key={x} className="font-medium text-zinc-600 dark:text-zinc-300 px-1.5 py-1 text-center">
                {valueLabel(xField, x)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {ys.map((y) => (
            <tr key={y}>
              <td className="font-medium text-zinc-600 dark:text-zinc-300 px-1.5 py-1 whitespace-nowrap">{valueLabel(yField, y)}</td>
              {xs.map((x) => {
                const cell = grid.get(`${y}\0${x}`);
                const value = cell?.value ?? null;
                const ratio = (value ?? 0) / maxVal;
                const alpha = Math.max(0.06, Math.min(0.85, ratio));
                const posts = cell?.posts ? ` (${cell.posts} ${cell.posts === 1 ? "post" : "posts"})` : "";
                return (
                  <td
                    key={x}
                    className="rounded px-2 py-2 text-center font-mono transition-colors"
                    style={value === null ? undefined : { backgroundColor: `color-mix(in srgb, var(--fg) ${Math.round(alpha * 100)}%, transparent)`, color: ratio > 0.55 ? "var(--bg)" : undefined }}
                    title={cell ? `${valueLabel(yField, y)} × ${valueLabel(xField, x)}: ${value === null ? "no numbers yet" : formatField(spec, valueField, value)}${posts}` : "No posts"}
                  >
                    {value === null ? <span className="text-zinc-500">—</span> : formatField(spec, valueField, value)}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function ScatterChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  const { width, measure } = useWidth();
  const xField = pickField(spec.options.x_field, data.columns, 0);
  const yField = pickField(spec.options.y_field, data.columns, 1);
  const seriesField = spec.options.series_field && data.columns.includes(spec.options.series_field) ? spec.options.series_field : null;
  const points = data.rows.flatMap((row) => {
    const [x, y] = [known(row[xField]), known(row[yField])];
    return x === null || y === null ? [] : [{ x, y, series: seriesField ? String(row[seriesField] ?? "All") : "All" }];
  });
  if (points.length === 0) return <EmptyChart />;

  const names = [...new Set(points.map((p) => p.series))];
  const maxX = Math.max(1, ...points.map((p) => p.x));
  const maxY = Math.max(1, ...points.map((p) => p.y));
  const plotW = width - PAD.left - PAD.right;
  const plotH = CHART_HEIGHT - PAD.top - PAD.bottom;
  const bottom = PAD.top + plotH;

  return (
    <div className="space-y-2">
      <div ref={measure} className="w-full overflow-hidden">
        <svg width={width} height={CHART_HEIGHT} className="block" role="img" aria-label={spec.title}>
          <line x1={PAD.left} x2={PAD.left} y1={PAD.top} y2={bottom} className="stroke-zinc-300 dark:stroke-zinc-700" />
          <line x1={PAD.left} x2={width - PAD.right} y1={bottom} y2={bottom} className="stroke-zinc-300 dark:stroke-zinc-700" />
          <text x={PAD.left - 6} y={PAD.top + 4} textAnchor="end" className={AXIS_TEXT}>
            {formatField(spec, yField, maxY)}
          </text>
          <text x={PAD.left + 6} y={PAD.top + 4} className={AXIS_TEXT}>
            {measureLabel(spec, yField)}
          </text>
          <text x={PAD.left - 6} y={bottom} textAnchor="end" className={AXIS_TEXT}>
            0
          </text>
          <text x={width - PAD.right} y={CHART_HEIGHT - 6} textAnchor="end" className={AXIS_TEXT}>
            {`${formatField(spec, xField, maxX)} ${measureLabel(spec, xField)}`}
          </text>
          {points.map((p, idx) => (
            <circle key={idx} cx={PAD.left + (p.x / maxX) * plotW} cy={bottom - (p.y / maxY) * plotH} r={4.5} fill={SERIES_COLORS[names.indexOf(p.series) % SERIES_COLORS.length]} fillOpacity={0.82}>
              <title>{[seriesField ? valueLabel(seriesField, p.series) : null, `${formatField(spec, xField, p.x)} ${unitLabel(spec, xField)}`, `${formatField(spec, yField, p.y)} ${unitLabel(spec, yField)}`].filter(Boolean).join(", ")}</title>
            </circle>
          ))}
        </svg>
      </div>
      <Legend names={names} label={(name) => (seriesField ? valueLabel(seriesField, name) : name)} />
    </div>
  );
}

function FunnelChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  if (data.rows.length === 0) return <EmptyChart />;
  const xField = pickField(spec.options.x_field, data.columns, 0);
  const valueField = pickField(spec.options.value_field ?? spec.options.y_field, data.columns, 1);
  const top = Math.max(1, ...data.rows.map((row) => known(row[valueField]) ?? 0));
  return (
    <ul className="space-y-3">
      {data.rows.map((row, idx) => (
        <li key={`${String(row[xField])}-${idx}`} className="space-y-1.5">
          <div className="flex items-baseline justify-center gap-3 text-sm">
            <span className="min-w-0 truncate">{valueLabel(xField, row[xField] ?? "Unknown")}</span>
            <span className="shrink-0 font-mono tabular-nums">{formatField(spec, valueField, row[valueField])}</span>
          </div>
          <Bar share={(known(row[valueField]) ?? 0) / top} centered />
        </li>
      ))}
    </ul>
  );
}

function WinnersFlopsGallery({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  if (data.rows.length === 0) return <EmptyChart message="Posts you publish show up here once their numbers sync." />;
  const winners = data.rows.filter((r) => String(r.tier) === "winner");
  const flops = data.rows.filter((r) => String(r.tier) === "flop");

  const renderRow = (row: Record<string, unknown>, idx: number) => {
    const isExternal = Number(row.is_external ?? 0) === 1 || String(row.draft_kind) === "external";
    const number = (field: string, unit: string) => (known(row[field]) === null ? null : `${formatField(spec, field, row[field])} ${unit}`);
    const meta = [
      valueLabel("draft_kind", isExternal ? "external" : row.draft_kind),
      isExternal ? null : String(row.model_family ?? ""),
      number("impressions", "impressions"),
      known(row.profile_visits) ? number("profile_visits", "profile visits") : null,
      known(row.link_clicks) ? number("link_clicks", "link clicks") : null,
      number("engagement_rate", "engagement rate"),
    ].filter(Boolean);
    return (
      <li key={idx} className="space-y-1 py-3">
        <p className="whitespace-pre-wrap text-sm leading-relaxed">
          {String(row.post_text ?? "(no post text captured)")}
        </p>
        {row.context_text ? (
          <p className="text-xs text-zinc-500">
            Replying to @{String(row.context_author ?? "author")}: {String(row.context_text)}
          </p>
        ) : null}
        <p className="text-xs text-zinc-500">{meta.join(" · ")}</p>
      </li>
    );
  };

  const group = (label: string, rows: Array<Record<string, unknown>>, empty: string) => (
    <div>
      <h4 className="text-sm font-medium">{label}</h4>
      {rows.length === 0 ? (
        <p className="py-3 text-sm text-zinc-500">{empty}</p>
      ) : (
        <ul className="mt-1 divide-y divide-zinc-200 border-t border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
          {rows.map(renderRow)}
        </ul>
      )}
    </div>
  );

  return (
    <div className="grid gap-x-10 gap-y-6 md:grid-cols-2">
      {group("Top 10%", winners, "Nothing yet.")}
      {group("Bottom 10%", flops, "Nothing yet.")}
    </div>
  );
}

function TableChart({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  if (spec.options.gallery_mode && data.columns.includes("tier") && data.columns.includes("post_text")) {
    return <WinnersFlopsGallery spec={spec} data={data} />;
  }
  if (data.rows.length === 0) return <EmptyChart />;
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-left text-sm">
        <thead>
          <tr className="border-b border-zinc-200 text-zinc-500 dark:border-zinc-800">
            {data.columns.map((c) => (
              <th key={c} className="py-2 pr-4 font-normal whitespace-nowrap">
                {sentenceCase(measureLabel(spec, c))}
              </th>
            ))}
          </tr>
        </thead>
        <tbody className="divide-y divide-zinc-200 dark:divide-zinc-800">
          {data.rows.map((row, idx) => (
            <tr key={idx}>
              {data.columns.map((c) => {
                const v = row[c];
                const isNum = typeof v === "number";
                return (
                  <td
                    key={c}
                    className={`py-2.5 pr-4 max-w-xs truncate ${
                      isNum ? "font-mono text-zinc-800 dark:text-zinc-200" : "text-zinc-700 dark:text-zinc-300"
                    }`}
                  >
                    {c === "is_external" ? (Number(v) === 1 ? "Yes" : "No") : isNum ? formatField(spec, c, v) : valueLabel(c, v)}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function daysNote(spec: WidgetSpec, data: WidgetQueryResult): string | null {
  if (spec.view === "v_analytics_account_overview") return coveredNote(data.covers);
  if (spec.window_days === null) return null;
  return spec.window_days === 1 ? "Always the last day" : `Always the last ${spec.window_days} days`;
}

function missingRowsNote(spec: WidgetSpec, data: WidgetQueryResult): string | null {
  if (data.total_rows <= data.row_count) return null;
  const order = spec.sort?.column ?? spec.group_by[0];
  return order === "day" || order === "week" ? "Older days are not shown" : `Shows ${data.row_count} of ${data.total_rows}`;
}

export function chartNote(spec: WidgetSpec, data: WidgetQueryResult): string {
  const valueField = pickField(spec.options.value_field ?? spec.options.y_field, data.columns, data.columns.length - 1);
  const what = spec.options.subtitle || (spec.chart_type === "table" ? null : sentenceCase(measureLabel(spec, valueField)));
  return [what, daysNote(spec, data), missingRowsNote(spec, data)].filter(Boolean).join(" · ");
}

export function WidgetChartRenderer({ spec, data }: { spec: WidgetSpec; data: WidgetQueryResult }) {
  switch (spec.chart_type) {
    case "kpi":
      return <KpiChart spec={spec} data={data} />;
    case "line":
      return <LineChart spec={spec} data={data} />;
    case "bar":
      return <BarChart spec={spec} data={data} />;
    case "stacked_bar":
      return <StackedBarChart spec={spec} data={data} />;
    case "heatmap":
      return <HeatmapChart spec={spec} data={data} />;
    case "scatter":
      return <ScatterChart spec={spec} data={data} />;
    case "funnel":
      return <FunnelChart spec={spec} data={data} />;
    case "table":
    default:
      return <TableChart spec={spec} data={data} />;
  }
}
