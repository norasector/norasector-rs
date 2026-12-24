ALTER TABLE recordings ADD COLUMN transcription TEXT;
ALTER TABLE recordings ADD COLUMN correlation_id UUID;
CREATE INDEX idx_recordings_correlation_id ON recordings (correlation_id);
