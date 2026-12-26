import { input, muted } from "../../components/ui";

const WAITS = [0, 30, 60, 120, 300, 600, 1800, 3600];

export function waitWords(seconds: number): string {
  if (seconds === 0) return "No wait";
  const [count, unit] = seconds % 3600 === 0 ? [seconds / 3600, "hour"] : seconds % 60 === 0 ? [seconds / 60, "minute"] : [seconds, "second"];
  return `${count} ${unit}${count === 1 ? "" : "s"}`;
}

export function WaitBetweenParts({ seconds, isBusy, onChange }: { seconds: number; isBusy: boolean; onChange: (seconds: number) => void }) {
  const choices = [...new Set([...WAITS, seconds])].sort((a, b) => a - b);
  return (
    <label className={`flex items-center gap-2 text-sm ${muted}`}>
      Wait between the parts
      <select className={input} value={seconds} disabled={isBusy} onChange={(e) => onChange(Number(e.target.value))}>
        {choices.map((choice) => (
          <option key={choice} value={choice}>
            {waitWords(choice)}
          </option>
        ))}
      </select>
    </label>
  );
}
