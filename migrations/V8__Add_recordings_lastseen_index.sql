-- The /activity/last-seen endpoint (hit on every initial page load) runs:
--   SELECT system_id, tgid, MAX(ts) FROM recordings
--   WHERE ts > NOW() - INTERVAL '24 hours' GROUP BY system_id, tgid
-- There was no index leading with ts, so this full-scanned the entire
-- recordings history on every request. This composite lets Postgres do an
-- index-only range scan of just the last 24h of rows.
CREATE INDEX IF NOT EXISTS idx_recordings_ts_lastseen ON recordings (ts, system_id, tgid);
