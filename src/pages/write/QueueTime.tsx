import { useCallback, useRef, useState } from "react";
import { btn, input } from "../../components/ui";
import { scheduleFromLocalInput, scheduleToLocalInput } from "../../lib/creator";

const HOUR_MS = 3_600_000;

interface Props {
  time: string | null;
  bestTime: Date | null;
  isBusy: boolean;
  onTime: (iso: string | null) => void;
}

const nextHour = () => new Date(Math.ceil((Date.now() + 1) / HOUR_MS) * HOUR_MS);

export function QueueTime({ time, bestTime, isBusy, onTime }: Props) {
  const [isOpen, setOpen] = useState(time !== null);
  const known = useRef(time);
  const latest = useRef(onTime);
  latest.current = onTime;

  const store = useCallback((field: HTMLInputElement) => {
    const next = scheduleFromLocalInput(field.value);
    if (field.validity.badInput || next === known.current) return;
    known.current = next;
    latest.current(next);
  }, []);
  const storeWhenGone = useCallback(
    (field: HTMLInputElement | null) => {
      if (!field) return;
      return () => {
        if (field.value !== field.defaultValue) store(field);
      };
    },
    [store],
  );

  if (!isOpen) {
    return (
      <button type="button" className={btn} disabled={isBusy} onClick={() => setOpen(true)}>
        Set a time
      </button>
    );
  }
  return (
    <input
      ref={storeWhenGone}
      type="datetime-local"
      aria-label="Day and time"
      autoFocus={time === null}
      className={input}
      defaultValue={scheduleToLocalInput(time ?? (bestTime ?? nextHour()).toISOString())}
      disabled={isBusy}
      onBlur={(e) => store(e.currentTarget)}
      onKeyDown={(e) => {
        if (e.key === "Enter") store(e.currentTarget);
        if (e.key !== "Escape") return;
        e.currentTarget.value = scheduleToLocalInput(time);
        if (time === null) setOpen(false);
      }}
    />
  );
}
