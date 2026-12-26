import { useCallback, useRef, useState } from "react";
import { btn, input } from "../../components/ui";
import { clockTime, scheduleFromLocalInput, scheduleToLocalInput } from "../../lib/creator";

const HOUR_MS = 3_600_000;

interface Props {
  time: string | null;
  bestTime: Date | null;
  isBusy: boolean;
  onTime: (iso: string | null) => void;
}

const nextHour = () => new Date(Math.ceil((Date.now() + 1) / HOUR_MS) * HOUR_MS);

function shortWhen(date: Date): string {
  const isToday = date.toDateString() === new Date().toDateString();
  return `${isToday ? "today" : date.toLocaleDateString("en-US", { weekday: "short" })}, ${clockTime(date)}`;
}

export function QueueTime({ time, bestTime, isBusy, onTime }: Props) {
  const [isOpen, setOpen] = useState(time !== null);
  const known = useRef(time);
  const shown = useRef<HTMLInputElement | null>(null);
  const latest = useRef(onTime);
  latest.current = onTime;

  const store = useCallback((field: HTMLInputElement) => {
    const next = scheduleFromLocalInput(field.value);
    if (field.validity.badInput || next === known.current) return;
    known.current = next;
    latest.current(next);
  }, []);
  const storeChange = useCallback(
    (field: HTMLInputElement) => {
      if (field.value !== field.defaultValue) store(field);
    },
    [store],
  );
  const storeWhenGone = useCallback(
    (field: HTMLInputElement) => {
      shown.current = field;
      return () => {
        shown.current = null;
        storeChange(field);
      };
    },
    [storeChange],
  );
  const leave = (field: HTMLInputElement) => {
    storeChange(field);
    if (known.current === null) setOpen(false);
  };
  const takeBestTime = (best: Date) => {
    if (shown.current) shown.current.value = shown.current.defaultValue;
    onTime(scheduleFromLocalInput(scheduleToLocalInput(best.toISOString())));
  };

  return (
    <>
      {isOpen ? (
        <input
          ref={storeWhenGone}
          type="datetime-local"
          aria-label="Day and time"
          autoFocus={time === null}
          className={input}
          defaultValue={scheduleToLocalInput(time ?? (bestTime ?? nextHour()).toISOString())}
          disabled={isBusy}
          onBlur={({ currentTarget }) => {
            if (document.querySelector("button:active")) window.addEventListener("click", () => leave(currentTarget), { once: true });
            else leave(currentTarget);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") store(e.currentTarget);
            if (e.key !== "Escape") return;
            e.currentTarget.value = scheduleToLocalInput(time);
            if (time === null) setOpen(false);
          }}
        />
      ) : (
        <button type="button" className={btn} disabled={isBusy} onClick={() => setOpen(true)}>
          Set a time
        </button>
      )}
      {time === null && bestTime && (
        <button type="button" className={btn} disabled={isBusy} onClick={() => takeBestTime(bestTime)}>
          {`Best time: ${shortWhen(bestTime)}`}
        </button>
      )}
    </>
  );
}
