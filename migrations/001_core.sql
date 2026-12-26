CREATE TABLE records (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL,
    title TEXT NOT NULL CHECK(length(trim(title))>0),
    summary TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    number INTEGER UNIQUE CHECK(number >= 0),
    version TEXT,
    prefix TEXT CHECK(prefix IN ('IDEA','EXP','PROTO')),
    privacy TEXT NOT NULL DEFAULT 'local' CHECK(privacy IN ('local','request','demo'))
);
CREATE TRIGGER permanent_number BEFORE UPDATE OF number ON records
WHEN OLD.number IS NOT NULL AND NEW.number IS NOT OLD.number
BEGIN SELECT RAISE(ABORT,'项目编号已授予'); END;
CREATE TRIGGER permanent_project BEFORE DELETE ON records
WHEN OLD.number IS NOT NULL
BEGIN SELECT RAISE(ABORT,'编号项目只能归档'); END;
CREATE TABLE aliases (
    record_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    alias TEXT NOT NULL,
    PRIMARY KEY(record_id,alias)
);
CREATE TABLE tags (
    record_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY(record_id,tag)
);
CREATE TABLE evidence (
    id TEXT PRIMARY KEY NOT NULL,
    record_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    field TEXT NOT NULL,
    value TEXT NOT NULL,
    file_id TEXT REFERENCES files(id) ON DELETE SET NULL,
    locator TEXT,
    origin TEXT NOT NULL DEFAULT 'manual',
    review_state TEXT NOT NULL DEFAULT 'pending'
);
CREATE INDEX evidence_record ON evidence(record_id);
CREATE INDEX evidence_file ON evidence(file_id);
CREATE TABLE events (
    id TEXT PRIMARY KEY NOT NULL,
    record_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    date_value TEXT,
    precision TEXT NOT NULL DEFAULT 'unknown',
    source_id TEXT REFERENCES evidence(id) ON DELETE SET NULL
);
CREATE INDEX events_record ON events(record_id,date_value);
CREATE TABLE links (
    from_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    relation TEXT NOT NULL,
    to_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    origin TEXT NOT NULL DEFAULT 'manual',
    confirmed INTEGER NOT NULL DEFAULT 0 CHECK(confirmed IN (0,1)),
    PRIMARY KEY(from_id,relation,to_id)
);
CREATE INDEX links_target ON links(to_id);
CREATE TABLE project_paths (
    record_id TEXT NOT NULL REFERENCES records(id),
    path TEXT NOT NULL UNIQUE,
    is_git INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(record_id,path)
);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
