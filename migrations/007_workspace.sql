CREATE TABLE project_state (
    record_id TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE,
    pinned INTEGER NOT NULL DEFAULT 0 CHECK(pinned IN (0,1)),
    goal TEXT NOT NULL DEFAULT '',
    next_step TEXT NOT NULL DEFAULT '',
    git_enabled INTEGER NOT NULL DEFAULT 0 CHECK(git_enabled IN (0,1))
);
CREATE TABLE work_context (
    device TEXT NOT NULL,
    object_id TEXT NOT NULL,
    title TEXT NOT NULL,
    route TEXT NOT NULL,
    anchor TEXT NOT NULL DEFAULT '',
    last_action TEXT NOT NULL,
    touched INTEGER NOT NULL,
    PRIMARY KEY(device,object_id)
);
CREATE INDEX latest_work ON work_context(device,touched DESC);
CREATE TABLE activities (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    object_id TEXT NOT NULL,
    label TEXT NOT NULL,
    target TEXT NOT NULL DEFAULT '',
    happened INTEGER NOT NULL DEFAULT (unixepoch()),
    undone INTEGER NOT NULL DEFAULT 0 CHECK(undone IN (0,1))
);
CREATE INDEX object_activity ON activities(object_id,seq DESC);
CREATE TABLE captures(
    record_id TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE,
    source_id TEXT REFERENCES records(id) ON DELETE SET NULL,
    anchor TEXT NOT NULL DEFAULT '',
    created INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE keywords(
    word TEXT PRIMARY KEY COLLATE NOCASE,
    synonym TEXT NOT NULL
);
CREATE INDEX project_documents ON locations(root_id,state);
