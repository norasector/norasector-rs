CREATE TABLE summaries (
    id SERIAL PRIMARY KEY,
    system_id INT NOT NULL,
    group_name VARCHAR(64) NOT NULL,
    summary TEXT NOT NULL,
    transcription_count INT NOT NULL DEFAULT 0,
    window_start TIMESTAMP WITHOUT TIME ZONE,
    window_end TIMESTAMP WITHOUT TIME ZONE,
    created_at TIMESTAMP WITHOUT TIME ZONE NOT NULL DEFAULT NOW()
);
CREATE INDEX idx_summaries_created_at ON summaries (created_at DESC);
