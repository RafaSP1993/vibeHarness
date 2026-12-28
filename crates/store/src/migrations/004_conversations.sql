CREATE TABLE providers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    base_url TEXT NOT NULL
) STRICT;

CREATE TABLE models (
    id TEXT PRIMARY KEY,
    provider_id TEXT NOT NULL REFERENCES providers (id),
    name TEXT NOT NULL,
    shown_name TEXT NOT NULL,
    context_window INTEGER NOT NULL CHECK (context_window > 0),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    UNIQUE (provider_id, name)
) STRICT;

-- For a million tokens, in millionths of a US dollar. A new price is a new row.
CREATE TABLE model_prices (
    id TEXT PRIMARY KEY,
    model_id TEXT NOT NULL REFERENCES models (id),
    valid_from INTEGER NOT NULL,
    input INTEGER NOT NULL CHECK (input >= 0),
    cached INTEGER NOT NULL CHECK (cached >= 0),
    output INTEGER NOT NULL CHECK (output >= 0),
    UNIQUE (model_id, valid_from)
) STRICT;

INSERT INTO providers VALUES
    ('01980000-0000-7000-8000-000000000101', 'mistral', 'https://api.mistral.ai');

-- The first one is the default.
INSERT INTO models VALUES
    ('01980000-0000-7000-8000-000000000201', '01980000-0000-7000-8000-000000000101',
     'mistral-large-4-0', 'Mistral Large 4', 1048576, 1),
    ('01980000-0000-7000-8000-000000000202', '01980000-0000-7000-8000-000000000101',
     'mistral-medium-3-5', 'Mistral Medium 3.5', 262144, 1),
    ('01980000-0000-7000-8000-000000000203', '01980000-0000-7000-8000-000000000101',
     'mistral-small-2603', 'Mistral Small 4', 262144, 1);

-- Read on 2026-12-28 in docs.mistral.ai.
INSERT INTO model_prices VALUES
    ('01980000-0000-7000-8000-000000000301', '01980000-0000-7000-8000-000000000201',
     0, 700000, 70000, 2100000),
    ('01980000-0000-7000-8000-000000000302', '01980000-0000-7000-8000-000000000202',
     0, 1500000, 150000, 7500000),
    ('01980000-0000-7000-8000-000000000303', '01980000-0000-7000-8000-000000000203',
     0, 150000, 15000, 600000);

-- The labels are never removed.
CREATE TABLE instances (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('chat', 'node')),
    title TEXT NOT NULL,
    model_id TEXT NOT NULL REFERENCES models (id),
    has_private INTEGER NOT NULL DEFAULT 0 CHECK (has_private IN (0, 1)),
    has_untrusted INTEGER NOT NULL DEFAULT 0 CHECK (has_untrusted IN (0, 1)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX instances_by_use ON instances (project_id, updated_at DESC, id DESC);

CREATE TABLE turns (
    id TEXT PRIMARY KEY,
    instance_id TEXT NOT NULL REFERENCES instances (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    status TEXT NOT NULL
        CHECK (status IN ('running', 'completed', 'failed', 'stopped', 'interrupted')),
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    UNIQUE (instance_id, seq)
) STRICT;

CREATE UNIQUE INDEX one_running_turn ON turns (instance_id) WHERE status = 'running';

-- What the provider did not say is NULL. With `cost_is_maximum`, the real cost is not known.
CREATE TABLE model_calls (
    id TEXT PRIMARY KEY,
    turn_id TEXT NOT NULL REFERENCES turns (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    model_id TEXT NOT NULL REFERENCES models (id),
    price_id TEXT NOT NULL REFERENCES model_prices (id),
    spending_id TEXT NOT NULL,
    prompt_version INTEGER NOT NULL,
    status TEXT NOT NULL
        CHECK (status IN ('running', 'completed', 'failed', 'stopped', 'interrupted')),
    stop_reason TEXT,
    original_reason TEXT,
    error_kind TEXT,
    input_uncached INTEGER CHECK (input_uncached >= 0),
    cache_read INTEGER CHECK (cache_read >= 0),
    cache_write INTEGER CHECK (cache_write >= 0),
    output INTEGER CHECK (output >= 0),
    reasoning INTEGER CHECK (reasoning >= 0),
    cost INTEGER NOT NULL CHECK (cost >= 0),
    cost_is_maximum INTEGER NOT NULL CHECK (cost_is_maximum IN (0, 1)),
    started_at INTEGER NOT NULL,
    first_token_at INTEGER,
    finished_at INTEGER,
    UNIQUE (turn_id, seq)
) STRICT;

CREATE INDEX running_calls ON model_calls (id) WHERE status = 'running';

CREATE TABLE messages (
    id TEXT PRIMARY KEY,
    instance_id TEXT NOT NULL REFERENCES instances (id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL REFERENCES turns (id) ON DELETE CASCADE,
    model_call_id TEXT UNIQUE REFERENCES model_calls (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('user', 'assistant', 'tool', 'harness')),
    complete INTEGER NOT NULL CHECK (complete IN (0, 1)),
    schema_version INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (instance_id, seq),
    CHECK ((role = 'assistant') = (model_call_id IS NOT NULL))
) STRICT;

CREATE INDEX messages_by_turn ON messages (turn_id);

CREATE TABLE parts (
    message_id TEXT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    type TEXT NOT NULL CHECK (type IN ('text', 'reasoning', 'refusal', 'unknown')),
    origin TEXT NOT NULL
        CHECK (origin IN ('user', 'model', 'tool', 'file', 'memory', 'node', 'harness')),
    authority TEXT NOT NULL CHECK (authority IN ('instruction', 'data')),
    untrusted INTEGER NOT NULL CHECK (untrusted IN (0, 1)),
    private INTEGER NOT NULL CHECK (private IN (0, 1)),
    body TEXT NOT NULL,
    PRIMARY KEY (message_id, position),
    CHECK (authority = 'data' OR origin IN ('user', 'harness'))
) STRICT;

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

CREATE TRIGGER messages_no_reopen BEFORE UPDATE OF complete ON messages
WHEN OLD.complete = 1
BEGIN SELECT RAISE(ABORT, 'a finished message cannot be changed'); END;

-- What the provider sent, only to send it back.
CREATE TABLE replay_records (
    model_call_id TEXT PRIMARY KEY REFERENCES model_calls (id) ON DELETE CASCADE,
    format TEXT NOT NULL,
    body BLOB NOT NULL
) STRICT;
