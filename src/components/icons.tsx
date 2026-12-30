import type { ReactNode } from "react";
import type { SectionId } from "../lib/place";

const PATHS: Record<SectionId, ReactNode> = {
  today: (
    <>
      <rect x="4" y="5.5" width="16" height="14.5" rx="2.5" />
      <path d="M4 10h16M8.5 3v4M15.5 3v4" />
      <path d="m9.2 14.8 2 2 3.6-3.6" />
    </>
  ),
  scout: (
    <>
      <circle cx="11" cy="11" r="6.5" />
      <path d="m16 16 4.5 4.5" />
    </>
  ),
  write: (
    <>
      <path d="M4 20h4L19.5 8.5a2.1 2.1 0 0 0-3-3L5 17Z" />
      <path d="m14.5 7.5 3 3" />
    </>
  ),
  inbox: (
    <>
      <path d="M4 13.5 6.4 5h11.2L20 13.5V19H4Z" />
      <path d="M4 13.5h4.5l1.2 2.3h4.6l1.2-2.3H20" />
    </>
  ),
  discover: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="m15.3 8.7-1.9 4.7-4.7 1.9 1.9-4.7Z" />
    </>
  ),
  analytics: (
    <>
      <path d="M4 20V10" />
      <path d="M10 20V4" />
      <path d="M16 20v-7" />
      <path d="M21 20H3" />
    </>
  ),
  voice: (
    <>
      <path d="M4 10v4M8 6.5v11M12 4v16M16 7.5v9M20 10.5v3" />
    </>
  ),
  settings: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M12 2.8v2.4M12 18.8v2.4M4.6 7.4l2 1.2M17.4 15.4l2 1.2M4.6 16.6l2-1.2M17.4 8.6l2-1.2" />
    </>
  ),
};

export function NavIcon({ id, className = "" }: { id: SectionId; className?: string }) {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={`shrink-0 ${className}`}>
      {PATHS[id]}
    </svg>
  );
}
