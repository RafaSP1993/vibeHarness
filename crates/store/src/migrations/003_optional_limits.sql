-- The limits of money are optional: NULL is no limit. The old default ones disappear,
-- unless the user saved the limits.
CREATE TABLE new_budgets (
    scope TEXT PRIMARY KEY CHECK (scope IN ('turn', 'day')),
    max_cost INTEGER CHECK (max_cost >= 0),
    max_calls INTEGER CHECK (max_calls >= 0)
) STRICT;

INSERT INTO new_budgets
SELECT scope,
       CASE WHEN EXISTS (SELECT 1 FROM audit_log WHERE action = 'limits_saved') THEN max_cost END,
       max_calls
FROM budgets;

DROP TABLE budgets;
ALTER TABLE new_budgets RENAME TO budgets;
