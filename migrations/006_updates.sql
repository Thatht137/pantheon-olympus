ALTER TABLE inventory_sources ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
CREATE TABLE inventory_recent (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL UNIQUE REFERENCES inventory_items(id) ON DELETE CASCADE,
    change TEXT NOT NULL CHECK(change IN ('baseline','added','modified')),
    observed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
INSERT INTO inventory_recent(item_id,change)
SELECT id,'baseline' FROM (
    SELECT id,modified_ns FROM inventory_items ORDER BY modified_ns DESC,id DESC LIMIT 2048
) ORDER BY modified_ns,id;
CREATE TABLE suggestions (
    id TEXT PRIMARY KEY CHECK(id LIKE 'draft:%'),
    kind TEXT NOT NULL CHECK(kind IN ('study','experiment','reading','book','note','exhibit','idea','map')),
    title TEXT NOT NULL CHECK(length(trim(title)) BETWEEN 1 AND 160)
);
CREATE TABLE suggestion_items (
    suggestion TEXT NOT NULL REFERENCES suggestions(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES inventory_items(id) ON DELETE CASCADE,
    subject TEXT NOT NULL DEFAULT '',
    locator TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(suggestion,item_id)
);
CREATE INDEX suggested_item ON suggestion_items(item_id);
CREATE TRIGGER empty_suggestion AFTER DELETE ON suggestion_items
WHEN NOT EXISTS(SELECT 1 FROM suggestion_items WHERE suggestion=OLD.suggestion)
BEGIN
    DELETE FROM suggestions WHERE id=OLD.suggestion;
END;
