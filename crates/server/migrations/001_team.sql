CREATE TABLE users (
    id uuid PRIMARY KEY,
    username text NOT NULL UNIQUE,
    role text NOT NULL CHECK (role IN ('member','admin')),
    disabled boolean NOT NULL DEFAULT false,
    password_hash text NOT NULL,
    quota_bytes bigint NOT NULL DEFAULT 1073741824 CHECK (quota_bytes >= 0),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE sessions (
    token_hash bytea PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users,
    expires_at timestamptz NOT NULL DEFAULT now()+interval '30 days'
);
CREATE INDEX sessions_owner ON sessions(user_id);
CREATE TABLE invitations (
    token_hash bytea PRIMARY KEY,
    creator uuid NOT NULL REFERENCES users,
    expires_at timestamptz NOT NULL DEFAULT now()+interval '7 days'
);
CREATE TABLE audit (
    id uuid PRIMARY KEY,
    actor text NOT NULL,
    action text NOT NULL,
    target text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX audit_time ON audit(created_at DESC);

CREATE TABLE settings (
    singleton bool PRIMARY KEY DEFAULT true CHECK (singleton),
    paused boolean NOT NULL DEFAULT false,
    model text NOT NULL DEFAULT 'deepseek-flash',
    concurrency int NOT NULL DEFAULT 2 CHECK(concurrency BETWEEN 1 AND 8),
    daily_tokens bigint NOT NULL DEFAULT 500000 CHECK(daily_tokens BETWEEN 1000 AND 1000000000),
    review_days int NOT NULL DEFAULT 30 CHECK(review_days BETWEEN 0 AND 365)
);
INSERT INTO settings DEFAULT VALUES;
-- A durable token reservation bounds concurrent calls across server processes.
CREATE TABLE model_calls (
    id uuid PRIMARY KEY,
    operation text NOT NULL,
    model text NOT NULL,
    tokens bigint NOT NULL CHECK(tokens >= 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    completed boolean NOT NULL DEFAULT false
);
CREATE INDEX model_calls_time ON model_calls(created_at);

CREATE TABLE submissions (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users,
    client_id text NOT NULL,
    title text NOT NULL,
    body text NOT NULL,
    source text NOT NULL,
    corrects uuid,
    entry_id uuid,
    status text NOT NULL DEFAULT 'queued' CHECK(status IN ('queued','running','retrying','published','failed','cancelled','withdrawn')),
    attempts int NOT NULL DEFAULT 0,
    error text,
    lease uuid,
    ready_at timestamptz NOT NULL DEFAULT now(),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (user_id,client_id)
);
CREATE INDEX queue_readiness ON submissions(ready_at,created_at)
    WHERE status IN ('queued','retrying','running');
CREATE INDEX submission_owner ON submissions(user_id,updated_at DESC);
CREATE VIEW submission_info AS
    SELECT s.id, s.user_id, u.username, s.title, s.source, s.status, s.entry_id,
           s.created_at, s.updated_at, s.attempts, s.error
    FROM submissions s JOIN users u ON s.user_id=u.id;

CREATE TABLE revisions (
    entry_id uuid NOT NULL,
    revision int NOT NULL,
    title text NOT NULL,
    body text NOT NULL,
    status text NOT NULL,
    tags text[] NOT NULL,
    source_ids uuid[] NOT NULL CHECK(cardinality(source_ids) > 0),
    related uuid[] NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(entry_id,revision)
);
CREATE INDEX revision_sources ON revisions USING gin (source_ids);
-- A withdrawn source must disappear from history, search and answers in one commit.
-- New revision numbers still count invisible rows to avoid reusing an old permalink.
CREATE VIEW visible_revisions AS
    SELECT * FROM revisions r WHERE NOT EXISTS (
        SELECT 1 FROM submissions s WHERE s.id=ANY(r.source_ids) AND s.status='withdrawn'
    );
CREATE VIEW current_entries AS
    SELECT DISTINCT ON (entry_id) * FROM visible_revisions ORDER BY entry_id,revision DESC;
CREATE VIEW entry_payload AS
    SELECT r.entry_id AS id,r.revision,r.title,r.body,r.status,r.tags,r.updated_at,
           ARRAY(SELECT e.entry_id FROM current_entries e WHERE e.entry_id=ANY(r.related)) AS related,
           (SELECT jsonb_agg(jsonb_build_object('submission_id',s.id,'source',s.source,'title',s.title)
                      ORDER BY s.created_at,s.id)
            FROM submissions s WHERE s.id=ANY(r.source_ids)) AS sources
    FROM visible_revisions r;
