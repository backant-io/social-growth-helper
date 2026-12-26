INSERT INTO creator_watchlist (id, profile_id, handle, added_at)
SELECT lower(hex(randomblob(16))), p.id, typed.handle, strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
FROM profiles p
JOIN (
    SELECT min(trim(j.value)) AS handle
    FROM app_settings s, json_each(CASE WHEN json_valid(s.value) THEN s.value ELSE '[]' END) j
    WHERE s.key = 'scout_watchlist' AND j.type = 'text'
    GROUP BY lower(trim(j.value))
) typed
WHERE length(typed.handle) BETWEEN 1 AND 15 AND typed.handle NOT GLOB '*[^A-Za-z0-9_]*'
  AND NOT EXISTS (SELECT 1 FROM creator_watchlist w WHERE w.profile_id = p.id AND lower(w.handle) = lower(typed.handle));

DELETE FROM app_settings WHERE key = 'scout_watchlist';
