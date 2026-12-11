-- Migration 17: Research accumulates what worked. Additive only.

-- Which reply format (comment meta) a generated variant says it followed, and which one the chosen draft used.
ALTER TABLE draft_variants ADD COLUMN reply_format_id TEXT;
ALTER TABLE reply_drafts ADD COLUMN reply_format_id TEXT;

-- Personal hit rate per reply format, recomputed after each stats sync: published replies that used it,
-- how many of those have mature stats, and how many of those did at least as well as the user's usual reply.
-- retired_at is set when the user retires the format; retired formats are never drafted with or re-suggested.
ALTER TABLE reply_formats ADD COLUMN uses INTEGER NOT NULL DEFAULT 0;
ALTER TABLE reply_formats ADD COLUMN measured INTEGER NOT NULL DEFAULT 0;
ALTER TABLE reply_formats ADD COLUMN hits INTEGER NOT NULL DEFAULT 0;
ALTER TABLE reply_formats ADD COLUMN retired_at TEXT;
