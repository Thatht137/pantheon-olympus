CREATE TABLE inventory_sources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL DEFAULT 'directory' CHECK(kind IN ('directory','file')),
    files INTEGER NOT NULL DEFAULT 0,
    bytes INTEGER NOT NULL DEFAULT 0,
    excluded INTEGER NOT NULL DEFAULT 0,
    errors INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE inventory_directories (
    id INTEGER PRIMARY KEY,
    source_id INTEGER NOT NULL REFERENCES inventory_sources(id) ON DELETE CASCADE,
    path TEXT NOT NULL
);
CREATE INDEX inventory_source_dirs ON inventory_directories(source_id);

CREATE TABLE inventory_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    directory_id INTEGER NOT NULL REFERENCES inventory_directories(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    size INTEGER NOT NULL CHECK(size >= 0),
    modified_ns INTEGER NOT NULL
);
CREATE INDEX inventory_directory_items ON inventory_items(directory_id);
