CREATE TABLE extractions (
    file_id TEXT PRIMARY KEY NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    method TEXT NOT NULL CHECK(method IN ('ocr','pdf')),
    engine TEXT NOT NULL,
    language TEXT NOT NULL,
    pages INTEGER NOT NULL CHECK(pages > 0),
    pdf_pages TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

UPDATE records SET privacy='local' WHERE privacy='request';
CREATE TRIGGER reset_model_grants AFTER UPDATE OF privacy ON records
WHEN OLD.privacy IS NOT NEW.privacy
BEGIN
    INSERT OR REPLACE INTO settings(key,value) VALUES('model_epoch',lower(hex(randomblob(16))));
END;
