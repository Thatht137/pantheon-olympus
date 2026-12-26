CREATE TABLE roots (
    id TEXT PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    record_id TEXT REFERENCES records(id) ON DELETE SET NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    scan_token TEXT NOT NULL DEFAULT '',
    last_scan TEXT
);

CREATE TABLE files (
    id TEXT PRIMARY KEY,
    content_hash TEXT NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    media_type TEXT NOT NULL,
    extraction_state TEXT NOT NULL DEFAULT 'unindexed',
    body TEXT NOT NULL DEFAULT ''
);

CREATE TABLE locations (
    file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    device_id TEXT NOT NULL DEFAULT 'local',
    path TEXT NOT NULL,
    root_id TEXT NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
    state TEXT NOT NULL DEFAULT 'available',
    last_seen TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    mtime_ns INTEGER NOT NULL DEFAULT 0,
    fingerprint TEXT NOT NULL DEFAULT '',
    scan_token TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(file_id,path)
);
CREATE UNIQUE INDEX current_path ON locations(path) WHERE state!='changed';
CREATE INDEX root_locations ON locations(root_id,scan_token);

CREATE TABLE record_files (
    record_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    PRIMARY KEY(record_id,file_id)
);
CREATE INDEX attached_file ON record_files(file_id);

CREATE TABLE operations (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    payload TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX operation_state ON operations(state);
