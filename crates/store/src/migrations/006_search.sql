-- What can be found: the title of a conversation, or the text of one of its messages.
CREATE TABLE search_items (
    id INTEGER PRIMARY KEY,
    instance_id TEXT NOT NULL REFERENCES instances (id) ON DELETE CASCADE,
    message_id TEXT UNIQUE REFERENCES messages (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX search_items_by_instance ON search_items (instance_id);

-- With the beginnings of two and three letters, to search while the user types.
CREATE VIRTUAL TABLE search USING fts5 (
    body, tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
);

-- Without it, the words of a deleted text would stay in the file.
INSERT INTO search (search, rank) VALUES ('secure-delete', 1);

CREATE VIEW visible_texts AS
SELECT message_id, group_concat(body, '' ORDER BY position) AS body
FROM parts WHERE type = 'text' GROUP BY message_id;

INSERT INTO search_items (instance_id) SELECT id FROM instances WHERE title <> '';
INSERT INTO search_items (instance_id, message_id)
SELECT instance_id, id FROM messages WHERE complete = 1;

INSERT INTO search (rowid, body)
SELECT search_items.id, title FROM search_items JOIN instances ON instances.id = instance_id
WHERE message_id IS NULL;
INSERT INTO search (rowid, body)
SELECT id, body FROM search_items JOIN visible_texts USING (message_id);

CREATE TRIGGER search_title AFTER UPDATE OF title ON instances WHEN NEW.title <> OLD.title
BEGIN
    DELETE FROM search_items WHERE instance_id = NEW.id AND message_id IS NULL;
    INSERT INTO search_items (instance_id) VALUES (NEW.id);
    INSERT INTO search (rowid, body) VALUES (last_insert_rowid(), NEW.title);
END;

-- A message no longer changes after this.
CREATE TRIGGER search_message AFTER UPDATE OF complete ON messages
WHEN NEW.complete = 1 AND OLD.complete = 0
BEGIN
    INSERT INTO search_items (instance_id, message_id) VALUES (NEW.instance_id, NEW.id);
    INSERT INTO search (rowid, body)
    SELECT id, body FROM search_items JOIN visible_texts USING (message_id)
    WHERE message_id = NEW.id;
END;

CREATE TRIGGER search_forgotten AFTER DELETE ON search_items
BEGIN
    DELETE FROM search WHERE rowid = OLD.id;
END;
