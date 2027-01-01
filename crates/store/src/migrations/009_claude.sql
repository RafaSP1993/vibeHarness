-- The app can call them now.
UPDATE models SET enabled = 1
WHERE provider_id = (SELECT id FROM providers WHERE name = 'anthropic');
