-- Private changes are ordered per user. Writers lock the corresponding users
-- row before allocating a revision, so an advancing cursor cannot skip a
-- still-uncommitted change. Each revision is also a restorable snapshot.
CREATE TABLE private_revisions (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    revision BIGINT NOT NULL CHECK (revision > 0),
    note_id UUID NOT NULL,
    note JSONB NOT NULL CHECK (note->>'id' = note_id::text),
    bytes BIGINT NOT NULL CHECK (bytes > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, revision)
);
CREATE INDEX private_note_history ON private_revisions (user_id, note_id, revision DESC);

-- Never reuse objects across users, even when sha256 matches. The reserved
-- size counts against quota from the first chunk until completion or expiry.
CREATE TABLE private_objects (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    size BIGINT NOT NULL CHECK (size >= 0),
    received BIGINT NOT NULL CHECK (received BETWEEN 0 AND size),
    complete BOOLEAN NOT NULL DEFAULT false CHECK (NOT complete OR received = size),
    touched TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, sha256)
);
CREATE INDEX private_partial_objects ON private_objects (user_id, touched) WHERE NOT complete;

CREATE TABLE private_chunks (
    user_id UUID NOT NULL,
    sha256 TEXT NOT NULL,
    at_byte BIGINT NOT NULL CHECK (at_byte >= 0),
    data BYTEA NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 1048576),
    PRIMARY KEY (user_id, sha256, at_byte),
    FOREIGN KEY (user_id, sha256) REFERENCES private_objects(user_id, sha256) ON DELETE CASCADE
);
