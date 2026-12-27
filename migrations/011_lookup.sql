CREATE INDEX project_status ON records(kind,status);
CREATE INDEX project_root ON roots(record_id);
CREATE INDEX context_object ON work_context(object_id,touched);
CREATE INDEX file_lookup ON locations(path COLLATE NOCASE) WHERE state!='changed';
CREATE INDEX recent_metadata ON inventory_items(modified_ns DESC,id DESC);
CREATE INDEX event_date ON events(substr(date_value,1,4),record_id);
CREATE INDEX capture_source ON captures(source_id);
CREATE INDEX visible_inventory ON inventory_refs(record_id,title);
CREATE TABLE activity_reads(
    device TEXT NOT NULL,
    session TEXT NOT NULL,
    seq INTEGER NOT NULL REFERENCES inventory_recent(seq) ON DELETE CASCADE,
    PRIMARY KEY(device,seq)
);
CREATE TABLE project_inventory(
    root_id TEXT PRIMARY KEY REFERENCES roots(id) ON DELETE CASCADE,
    source_id INTEGER NOT NULL UNIQUE REFERENCES inventory_sources(id) ON DELETE CASCADE
);
CREATE TRIGGER drop_project_inventory BEFORE DELETE ON roots BEGIN
    DELETE FROM inventory_sources WHERE id IN (SELECT source_id FROM project_inventory WHERE root_id=OLD.id);
END;
CREATE TABLE git_snapshot(
    device TEXT NOT NULL,
    project TEXT NOT NULL,
    path TEXT NOT NULL,
    sampled TEXT NOT NULL,
    data TEXT NOT NULL,
    PRIMARY KEY(device,project,path),
    FOREIGN KEY(project,path) REFERENCES project_paths(record_id,path) ON DELETE CASCADE
);
CREATE TRIGGER forget_git AFTER UPDATE OF git_enabled ON project_state WHEN NEW.git_enabled=0 BEGIN
    DELETE FROM git_snapshot WHERE project=OLD.record_id;
END;
CREATE INDEX project_folders ON inventory_directories(path);
