CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

INSERT INTO projects VALUES
    ('01980000-0000-7000-8000-000000000001', 'Personal', CAST(unixepoch('subsec') * 1000 AS INTEGER));

CREATE TABLE tool_permissions (
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('deny', 'ask', 'allow')),
    PRIMARY KEY (project_id, tool)
) STRICT;

CREATE TABLE allowed_domains (
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (project_id, host)
) STRICT;

-- `arguments` is erased when the approval ends.
CREATE TABLE approvals (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    instance_id TEXT NOT NULL,
    tool TEXT NOT NULL,
    arguments TEXT,
    effect TEXT NOT NULL CHECK (effect IN ('inside', 'send_out', 'change_outside')),
    host TEXT,
    private INTEGER NOT NULL CHECK (private IN (0, 1)),
    action_hash BLOB NOT NULL CHECK (length(action_hash) = 32),
    status TEXT NOT NULL
        CHECK (status IN ('pending', 'approved', 'used', 'denied', 'expired', 'changed')),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    CHECK ((effect = 'send_out') = (host IS NOT NULL)),
    CHECK ((status IN ('pending', 'approved')) = (arguments IS NOT NULL))
) STRICT;

CREATE INDEX open_approvals ON approvals (expires_at) WHERE status IN ('pending', 'approved');

-- Money is in millionths of a US dollar.
CREATE TABLE budgets (
    scope TEXT PRIMARY KEY CHECK (scope IN ('turn', 'day')),
    max_cost INTEGER NOT NULL CHECK (max_cost >= 0),
    max_calls INTEGER CHECK (max_calls >= 0)
) STRICT;

INSERT INTO budgets VALUES ('turn', 1000000, 25), ('day', 5000000, NULL);

CREATE TABLE spending (
    id TEXT PRIMARY KEY,
    turn_id TEXT NOT NULL,
    day TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('reserved', 'settled')),
    cost INTEGER NOT NULL CHECK (cost >= 0),
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX spending_by_turn ON spending (turn_id);
CREATE INDEX spending_by_day ON spending (day);

-- Holds identifiers and hashes, never content. Each hash covers the previous one.
CREATE TABLE audit_log (
    seq INTEGER PRIMARY KEY,
    time INTEGER NOT NULL,
    actor TEXT NOT NULL CHECK (actor IN ('user', 'model', 'harness')),
    action TEXT NOT NULL,
    object_id TEXT,
    args_hash BLOB CHECK (length(args_hash) = 32),
    prev_hash BLOB NOT NULL CHECK (length(prev_hash) = 32),
    hash BLOB NOT NULL CHECK (length(hash) = 32)
) STRICT;

CREATE TRIGGER audit_log_no_update BEFORE UPDATE ON audit_log
BEGIN SELECT RAISE(ABORT, 'the audit log cannot be changed'); END;

CREATE TRIGGER audit_log_no_delete BEFORE DELETE ON audit_log
BEGIN SELECT RAISE(ABORT, 'the audit log cannot be changed'); END;

-- `INSERT OR REPLACE` deletes without firing the trigger above.
CREATE TRIGGER audit_log_no_replace BEFORE INSERT ON audit_log
WHEN EXISTS (SELECT 1 FROM audit_log WHERE seq = NEW.seq)
BEGIN SELECT RAISE(ABORT, 'the audit log cannot be changed'); END;
