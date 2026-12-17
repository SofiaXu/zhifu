-- Summary exchange is append-only and has a separate cursor from ordinary notes.
CREATE TABLE private_records (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    scope text NOT NULL CHECK(scope ~ '^[0-9a-f]{64}$'),
    revision bigint NOT NULL CHECK(revision>0),
    record_id text NOT NULL CHECK(record_id ~ '^[0-9a-f]{64}$'),
    record jsonb NOT NULL,
    bytes bigint NOT NULL CHECK(bytes BETWEEN 1 AND 32768),
    PRIMARY KEY(user_id,scope,revision),
    UNIQUE(user_id,record_id)
);

ALTER TABLE settings ADD COLUMN offline_hours int NOT NULL DEFAULT 24
    CHECK(offline_hours BETWEEN 0 AND 168);

-- One compacted change row per entry. A transactional counter avoids sequence
-- gaps and prevents commit reordering. Only identifiers, never bodies, are logged.
CREATE TABLE team_index_clock (
    singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
    epoch uuid NOT NULL DEFAULT gen_random_uuid(),
    head bigint NOT NULL CHECK(head>=0)
);
CREATE TABLE team_index_changes (
    entry_id uuid PRIMARY KEY,
    cursor bigint NOT NULL UNIQUE
);
INSERT INTO team_index_changes(entry_id,cursor)
    SELECT entry_id,row_number() OVER (ORDER BY entry_id) FROM current_entries;
INSERT INTO team_index_clock(head) SELECT count(*) FROM team_index_changes;

CREATE FUNCTION advance_team_index(changed uuid) RETURNS void LANGUAGE plpgsql AS $$
DECLARE new_cursor bigint;
BEGIN
    UPDATE team_index_clock SET head=head+1 RETURNING head INTO new_cursor;
    INSERT INTO team_index_changes(entry_id,cursor) VALUES(changed,new_cursor)
    ON CONFLICT(entry_id) DO UPDATE SET cursor=EXCLUDED.cursor;
END $$;

CREATE FUNCTION index_new_revision() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM advance_team_index(NEW.entry_id);
    RETURN NEW;
END $$;
CREATE TRIGGER revision_published AFTER INSERT ON revisions FOR EACH ROW
    EXECUTE FUNCTION index_new_revision();

CREATE FUNCTION index_withdrawn_source() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE target uuid;
BEGIN
    -- A source can invalidate several revisions. Recompute dependent links too.
    FOR target IN
        WITH affected AS (SELECT DISTINCT entry_id FROM revisions WHERE NEW.id=ANY(source_ids))
        SELECT entry_id FROM affected
        UNION
        SELECT e.entry_id FROM current_entries e JOIN affected a ON a.entry_id=ANY(e.related)
    LOOP
        PERFORM advance_team_index(target);
    END LOOP;
    RETURN NEW;
END $$;
CREATE TRIGGER source_withdrawn AFTER UPDATE OF status ON submissions FOR EACH ROW
    WHEN (NEW.status='withdrawn' AND OLD.status<>'withdrawn')
    EXECUTE FUNCTION index_withdrawn_source();
