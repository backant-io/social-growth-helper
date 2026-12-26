import { btn, muted } from "./ui";

export function WatchedFeed({ count, onChoose }: { count: number; onChoose: () => void }) {
  if (count === 0) {
    return (
      <p className="flex flex-wrap items-center gap-3 text-sm">
        <span>You watch no profiles yet.</span>
        <button type="button" className={btn} onClick={onChoose}>
          Choose profiles
        </button>
      </p>
    );
  }
  return <p className={`text-sm ${muted}`}>{`First the new posts of the ${count === 1 ? "profile" : `${count} profiles`} that you watch, then your feed.`}</p>;
}
