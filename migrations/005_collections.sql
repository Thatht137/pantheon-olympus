CREATE TABLE highlights (
    position INTEGER PRIMARY KEY CHECK(position >= 0),
    record_id TEXT NOT NULL UNIQUE REFERENCES records(id) ON DELETE CASCADE,
    mark TEXT NOT NULL DEFAULT '',
    caption TEXT NOT NULL DEFAULT '',
    symbol TEXT NOT NULL DEFAULT ''
);

CREATE TABLE inventory_refs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    record_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    source_id INTEGER NOT NULL REFERENCES inventory_sources(id) ON DELETE CASCADE,
    directory TEXT NOT NULL,
    title TEXT NOT NULL,
    size INTEGER NOT NULL CHECK(size >= 0),
    modified_ns INTEGER NOT NULL,
    UNIQUE(record_id,source_id,directory,title)
);
CREATE INDEX inventory_refs_source ON inventory_refs(source_id);
CREATE INDEX inventory_lookup ON inventory_directories(source_id,path);

CREATE VIEW restricted_records AS
SELECT r.id FROM records r
WHERE (r.kind!='file' AND r.privacy!='request')
    OR EXISTS(SELECT 1 FROM highlights h WHERE h.record_id=r.id)
    OR EXISTS(SELECT 1 FROM tags t WHERE t.record_id=r.id
        AND lower(t.tag) IN ('插曲','私人','私密','private','local-only'));

CREATE TABLE handoffs (
    token TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('record','file','text','excerpt')),
    target TEXT NOT NULL,
    digest TEXT NOT NULL,
    expires INTEGER NOT NULL,
    state TEXT NOT NULL DEFAULT 'ready' CHECK(state IN ('ready','sent','proposed')),
    suggestion TEXT,
    UNIQUE(kind,target)
);

CREATE TRIGGER withdraw_handoffs AFTER UPDATE OF privacy ON records
WHEN OLD.privacy='request' AND NEW.privacy!='request'
BEGIN
    DELETE FROM handoffs WHERE
        (kind IN ('record','text') AND target=NEW.id) OR
        (kind IN ('file','excerpt') AND EXISTS (
            SELECT 1 FROM inventory_refs a JOIN inventory_directories d
            ON d.source_id=a.source_id AND d.path=a.directory JOIN inventory_items i
            ON i.directory_id=d.id AND i.title=a.title
            WHERE a.record_id=NEW.id AND instr(','||target||',',','||i.id||',')>0
        ));
END;
