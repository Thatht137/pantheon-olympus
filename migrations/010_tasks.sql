CREATE TABLE project_devices(
    project TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    device TEXT NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY(project,device)
);
CREATE TABLE task_definitions(
    id TEXT PRIMARY KEY,
    device TEXT NOT NULL,
    project TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('job','editor','terminal')),
    program TEXT NOT NULL,
    argv TEXT NOT NULL,
    cwd TEXT NOT NULL,
    variables TEXT NOT NULL DEFAULT '[]',
    log TEXT NOT NULL CHECK(log IN ('memory','off')),
    revision TEXT NOT NULL,
    UNIQUE(device,project,name)
);
CREATE TABLE task_trust (
    task TEXT PRIMARY KEY REFERENCES task_definitions(id) ON DELETE CASCADE,
    identity TEXT NOT NULL
);
CREATE TABLE task_runs(
    id TEXT PRIMARY KEY,
    device TEXT NOT NULL,
    project TEXT NOT NULL,
    task TEXT NOT NULL,
    name TEXT NOT NULL,
    state TEXT NOT NULL,
    launched INTEGER NOT NULL DEFAULT (unixepoch()),
    finished INTEGER,
    code INTEGER,
    identity TEXT NOT NULL
);
CREATE INDEX run_device ON task_runs(device,project,launched);
CREATE UNIQUE INDEX live_task ON task_runs(task) WHERE state IN ('starting','running','stopping');
CREATE TABLE root_boundaries(
    parent TEXT NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    PRIMARY KEY(parent,path)
);
