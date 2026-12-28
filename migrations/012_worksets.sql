CREATE TABLE project_favorites(
    device TEXT NOT NULL,
    project TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    position INTEGER NOT NULL,
    root_id TEXT REFERENCES roots(id) ON DELETE CASCADE,
    source_id INTEGER REFERENCES inventory_sources(id) ON DELETE CASCADE,
    PRIMARY KEY(device,project,path),
    CHECK((root_id IS NULL) != (source_id IS NULL))
);
CREATE TABLE reading_positions(
    device TEXT NOT NULL,
    project TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    root_id TEXT NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
    body INTEGER NOT NULL,
    side INTEGER NOT NULL,
    PRIMARY KEY(device,project,path)
);
