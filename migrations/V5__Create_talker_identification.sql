CREATE TABLE talker_aliases (
    id SERIAL PRIMARY KEY,
    system_id INT NOT NULL,
    src_id INT NOT NULL,
    alias VARCHAR(128) NOT NULL,
    role VARCHAR(64),
    department VARCHAR(128),
    notes TEXT,
    confirmed_at TIMESTAMP WITHOUT TIME ZONE NOT NULL DEFAULT NOW(),
    superseded_at TIMESTAMP WITHOUT TIME ZONE
);
CREATE UNIQUE INDEX idx_talker_aliases_active ON talker_aliases (system_id, src_id) WHERE superseded_at IS NULL;

CREATE TABLE talker_proposals (
    id SERIAL PRIMARY KEY,
    system_id INT NOT NULL,
    src_id INT NOT NULL,
    proposed_alias VARCHAR(128) NOT NULL,
    proposed_role VARCHAR(64),
    proposed_department VARCHAR(128),
    confidence REAL NOT NULL DEFAULT 0,
    reasoning TEXT NOT NULL,
    evidence_recordings JSONB NOT NULL DEFAULT '[]',
    status VARCHAR(16) NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'approved', 'rejected', 'superseded')),
    created_at TIMESTAMP WITHOUT TIME ZONE NOT NULL DEFAULT NOW(),
    reviewed_at TIMESTAMP WITHOUT TIME ZONE,
    reviewer_notes TEXT
);
CREATE INDEX idx_talker_proposals_status ON talker_proposals (status, created_at DESC);
CREATE INDEX idx_talker_proposals_src ON talker_proposals (system_id, src_id, status);
