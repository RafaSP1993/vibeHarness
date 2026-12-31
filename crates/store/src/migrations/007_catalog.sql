-- The most that a reply can have, with its reasoning. Without an effort, none is asked for.
ALTER TABLE models ADD COLUMN max_output INTEGER NOT NULL DEFAULT 16384 CHECK (max_output > 0);
ALTER TABLE models ADD COLUMN effort TEXT CHECK (effort IN ('low', 'medium', 'high'));

-- The `long_` ones are the prices of a request with more than `long_over` tokens of input.
ALTER TABLE model_prices ADD COLUMN cache_write INTEGER NOT NULL DEFAULT 0 CHECK (cache_write >= 0);
ALTER TABLE model_prices ADD COLUMN long_over INTEGER CHECK (long_over > 0);
ALTER TABLE model_prices ADD COLUMN long_input INTEGER CHECK (long_input >= 0);
ALTER TABLE model_prices ADD COLUMN long_cached INTEGER CHECK (long_cached >= 0);
ALTER TABLE model_prices ADD COLUMN long_cache_write INTEGER CHECK (long_cache_write >= 0);
ALTER TABLE model_prices ADD COLUMN long_output INTEGER CHECK (long_output >= 0)
    CHECK ((long_over IS NULL) + (long_input IS NULL) + (long_cached IS NULL)
           + (long_cache_write IS NULL) + (long_output IS NULL) IN (0, 5));

-- Mistral does not charge more for it.
UPDATE model_prices SET cache_write = input;

INSERT INTO providers VALUES
    ('01980000-0000-7000-8000-000000000102', 'anthropic', 'https://api.anthropic.com'),
    ('01980000-0000-7000-8000-000000000103', 'openai', 'https://api.openai.com'),
    ('01980000-0000-7000-8000-000000000104', 'gemini', 'https://generativelanguage.googleapis.com'),
    ('01980000-0000-7000-8000-000000000105', 'ollama', 'http://127.0.0.1:11434');

-- They cannot be chosen until each project has its list of allowed providers.
INSERT INTO models
    (id, provider_id, name, shown_name, context_window, enabled, max_output, effort)
VALUES
    ('01980000-0000-7000-8000-000000000211', '01980000-0000-7000-8000-000000000102',
     'claude-opus-5-6', 'Claude Opus 5.6', 1000000, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000212', '01980000-0000-7000-8000-000000000102',
     'claude-sonnet-5-6', 'Claude Sonnet 5.6', 1000000, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000213', '01980000-0000-7000-8000-000000000102',
     'claude-haiku-5-5', 'Claude Haiku 5.5', 1000000, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000221', '01980000-0000-7000-8000-000000000103',
     'gpt-6.3-astra', 'GPT-6.3 Astra', 1050000, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000222', '01980000-0000-7000-8000-000000000103',
     'gpt-6.2-sol', 'GPT-6.2 Sol', 1050000, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000223', '01980000-0000-7000-8000-000000000103',
     'gpt-6-luna', 'GPT-6 Luna', 1050000, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000231', '01980000-0000-7000-8000-000000000104',
     'gemini-4-carbon', 'Gemini 4 Carbon', 1048576, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000232', '01980000-0000-7000-8000-000000000104',
     'gemini-4-hydrogen', 'Gemini 4 Hydrogen', 1048576, 0, 32768, 'medium'),
    ('01980000-0000-7000-8000-000000000233', '01980000-0000-7000-8000-000000000104',
     'gemini-3.8-flash', 'Gemini 3.8 Flash', 1048576, 0, 32768, 'medium');

-- Read on 2026-12-28 in the pages of each provider. The dates are 2027-01-01 and 2027-01-12.
INSERT INTO model_prices
    (id, model_id, valid_from, input, cached, cache_write, output,
     long_over, long_input, long_cached, long_cache_write, long_output)
VALUES
    ('01980000-0000-7000-8000-000000000311', '01980000-0000-7000-8000-000000000211',
     0, 4000000, 200000, 5000000, 20000000, NULL, NULL, NULL, NULL, NULL),
    ('01980000-0000-7000-8000-000000000312', '01980000-0000-7000-8000-000000000212',
     0, 2000000, 100000, 2500000, 10000000, NULL, NULL, NULL, NULL, NULL),
    ('01980000-0000-7000-8000-000000000313', '01980000-0000-7000-8000-000000000213',
     0, 100000, 10000, 125000, 500000, 100000, 500000, 50000, 625000, 2500000),
    ('01980000-0000-7000-8000-000000000321', '01980000-0000-7000-8000-000000000221',
     0, 8000000, 400000, 10000000, 40000000, 272000, 16000000, 800000, 20000000, 60000000),
    ('01980000-0000-7000-8000-000000000322', '01980000-0000-7000-8000-000000000222',
     0, 2000000, 100000, 2500000, 10000000, 272000, 4000000, 200000, 5000000, 15000000),
    ('01980000-0000-7000-8000-000000000323', '01980000-0000-7000-8000-000000000223',
     0, 100000, 10000, 125000, 500000, 272000, 200000, 20000, 250000, 750000),
    ('01980000-0000-7000-8000-000000000331', '01980000-0000-7000-8000-000000000231',
     0, 4000000, 200000, 4000000, 20000000, NULL, NULL, NULL, NULL, NULL),
    ('01980000-0000-7000-8000-000000000332', '01980000-0000-7000-8000-000000000231',
     1799712000000, 4000000, 200000, 5000000, 20000000, NULL, NULL, NULL, NULL, NULL),
    ('01980000-0000-7000-8000-000000000333', '01980000-0000-7000-8000-000000000232',
     0, 1500000, 75000, 1500000, 7500000, NULL, NULL, NULL, NULL, NULL),
    ('01980000-0000-7000-8000-000000000334', '01980000-0000-7000-8000-000000000232',
     1799712000000, 1500000, 75000, 1875000, 7500000, NULL, NULL, NULL, NULL, NULL),
    ('01980000-0000-7000-8000-000000000335', '01980000-0000-7000-8000-000000000233',
     0, 750000, 75000, 750000, 3750000, NULL, NULL, NULL, NULL, NULL),
    ('01980000-0000-7000-8000-000000000336', '01980000-0000-7000-8000-000000000233',
     1798761600000, 1500000, 150000, 1500000, 7500000, NULL, NULL, NULL, NULL, NULL);

-- Whether some cost is not exact. Of the older ones, nobody saved it.
ALTER TABLE usage_history
    ADD COLUMN has_maximum INTEGER NOT NULL DEFAULT 1 CHECK (has_maximum IN (0, 1));

CREATE INDEX calls_by_time ON model_calls (started_at);
