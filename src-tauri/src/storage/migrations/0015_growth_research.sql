-- Growth hacking > Research runs: what formats and comment structures are working in the user's niches,
-- computed from posts already captured locally. result_json holds the typed run (see research::ResearchRun).
CREATE TABLE growth_research_runs (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    created_at TEXT NOT NULL,
    niches_json TEXT NOT NULL DEFAULT '[]',
    result_json TEXT NOT NULL
);

CREATE INDEX idx_growth_research_runs_profile ON growth_research_runs(profile_id, created_at DESC);
