-- The providers that a new project starts with.
ALTER TABLE providers ADD COLUMN default_allowed INTEGER NOT NULL DEFAULT 0
    CHECK (default_allowed IN (0, 1));
UPDATE providers SET default_allowed = 1 WHERE name = 'mistral';

-- Without its row, nothing of the project goes to that provider.
CREATE TABLE project_providers (
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL REFERENCES providers (id),
    PRIMARY KEY (project_id, provider_id)
) STRICT, WITHOUT ROWID;

INSERT INTO project_providers
SELECT projects.id, providers.id FROM projects JOIN providers ON default_allowed = 1;

-- The model that answers if the one of the conversation is down.
ALTER TABLE projects ADD COLUMN fallback_model_id TEXT REFERENCES models (id);
-- The model that should have answered.
ALTER TABLE model_calls ADD COLUMN fallback_from TEXT REFERENCES models (id);
