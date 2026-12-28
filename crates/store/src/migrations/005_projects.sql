-- With `deleting`, it is no longer shown and a task deletes it.
ALTER TABLE projects ADD COLUMN version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE projects ADD COLUMN deleting INTEGER NOT NULL DEFAULT 0 CHECK (deleting IN (0, 1));
ALTER TABLE instances ADD COLUMN version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE instances ADD COLUMN deleting INTEGER NOT NULL DEFAULT 0 CHECK (deleting IN (0, 1));

CREATE INDEX instances_to_delete ON instances (id) WHERE deleting = 1;

CREATE TABLE instruction_versions (
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    version INTEGER NOT NULL CHECK (version > 0),
    body TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (project_id, version)
) STRICT;

CREATE TRIGGER instruction_versions_no_update BEFORE UPDATE ON instruction_versions
BEGIN SELECT RAISE(ABORT, 'a version cannot be changed'); END;

-- The version that the call used. Without instructions, NULL.
ALTER TABLE model_calls ADD COLUMN instruction_version INTEGER;

-- `held` waits until the user confirms it.
CREATE TABLE queued_messages (
    id TEXT PRIMARY KEY,
    instance_id TEXT NOT NULL REFERENCES instances (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    body TEXT NOT NULL,
    model_id TEXT REFERENCES models (id),
    status TEXT NOT NULL CHECK (status IN ('waiting', 'held')),
    version INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    UNIQUE (instance_id, position)
) STRICT;

CREATE TABLE queued_quotes (
    queued_id TEXT NOT NULL REFERENCES queued_messages (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    source_message_id TEXT NOT NULL,
    quote_start INTEGER NOT NULL,
    quote_end INTEGER NOT NULL,
    PRIMARY KEY (queued_id, position)
) STRICT;

-- Only totals. They stay when conversations are deleted, so nothing else is linked.
CREATE TABLE usage_history (
    day TEXT NOT NULL,
    project_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    calls INTEGER NOT NULL,
    errors INTEGER NOT NULL,
    input_uncached INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    cache_write INTEGER NOT NULL,
    output INTEGER NOT NULL,
    reasoning INTEGER NOT NULL,
    cost INTEGER NOT NULL,
    PRIMARY KEY (day, project_id, model_id)
) STRICT;

-- The same table with quotes. Their source can be deleted, so it is not a reference.
CREATE TABLE new_parts (
    message_id TEXT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    type TEXT NOT NULL CHECK (type IN ('text', 'reasoning', 'refusal', 'unknown', 'quote')),
    origin TEXT NOT NULL
        CHECK (origin IN ('user', 'model', 'tool', 'file', 'memory', 'node', 'harness')),
    authority TEXT NOT NULL CHECK (authority IN ('instruction', 'data')),
    untrusted INTEGER NOT NULL CHECK (untrusted IN (0, 1)),
    private INTEGER NOT NULL CHECK (private IN (0, 1)),
    body TEXT NOT NULL,
    source_message_id TEXT,
    quote_start INTEGER,
    quote_end INTEGER,
    PRIMARY KEY (message_id, position),
    CHECK (authority = 'data' OR (origin IN ('user', 'harness') AND type <> 'quote')),
    CHECK (iif(type = 'quote',
               source_message_id IS NOT NULL AND quote_start >= 0 AND quote_end > quote_start,
               coalesce(source_message_id, quote_start, quote_end) IS NULL))
) STRICT;

INSERT INTO new_parts
SELECT message_id, position, type, origin, authority, untrusted, private, body, NULL, NULL, NULL
FROM parts;

DROP TABLE parts;
ALTER TABLE new_parts RENAME TO parts;

-- Only a reply that is being written can change.
CREATE TRIGGER parts_no_update BEFORE UPDATE ON parts
WHEN NOT EXISTS (
    SELECT 1 FROM messages JOIN model_calls ON model_calls.id = messages.model_call_id
    WHERE messages.id = OLD.message_id AND model_calls.status = 'running'
)
BEGIN SELECT RAISE(ABORT, 'a finished message cannot be changed'); END;

-- The parts of the user are inserted while their message is not complete.
CREATE TRIGGER parts_no_insert BEFORE INSERT ON parts
WHEN EXISTS (
    SELECT 1 FROM messages LEFT JOIN model_calls ON model_calls.id = messages.model_call_id
    WHERE messages.id = NEW.message_id
        AND iif(model_calls.id IS NULL, messages.complete, model_calls.status <> 'running')
)
BEGIN SELECT RAISE(ABORT, 'a finished message cannot be changed'); END;
