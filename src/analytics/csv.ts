import type { WidgetQueryResult } from "./types";

function escapeCsvCell(raw: string): string {
  const first = raw[0];
  const needsFormulaGuard =
    first === "=" ||
    first === "+" ||
    first === "@" ||
    first === "\t" ||
    first === "\r" ||
    (first === "-" && raw.length > 1 && !/^\d+(\.\d+)?$/.test(raw.slice(1)));
  const safe = needsFormulaGuard ? `'${raw}` : raw;
  if (/[,"\n\r]/.test(safe)) {
    return `"${safe.replace(/"/g, '""')}"`;
  }
  return safe;
}

function formatCell(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "number") return String(value);
  return escapeCsvCell(typeof value === "object" ? JSON.stringify(value) : String(value));
}

export function serializeWidgetCsv(result: WidgetQueryResult): string {
  const header = result.columns.map(escapeCsvCell).join(",");
  const rows = result.rows.map((row) =>
    result.columns.map((col) => formatCell(row[col])).join(","),
  );
  return [header, ...rows].join("\r\n");
}

export function csvFileName(title: string, days: number): string {
  const name = `${title}-${days}d`.replace(/[^a-zA-Z0-9_-]+/g, "-").replace(/^-+|-+$/g, "");
  return `${name}.csv`;
}

export function downloadInBrowser(fileName: string, csvContent: string): void {
  const blob = new Blob([csvContent], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = fileName;
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
}
