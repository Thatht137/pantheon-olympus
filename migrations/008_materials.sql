CREATE TABLE material_groups (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    fingerprint TEXT NOT NULL,
    locator TEXT NOT NULL,
    snippet TEXT NOT NULL,
    title TEXT NOT NULL,
    subject TEXT REFERENCES records(id) ON DELETE SET NULL,
    rule TEXT NOT NULL,
    kind TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'open' CHECK(state IN ('open','deferred','ignored','applied','undone')),
    until_time INTEGER,
    created INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE(source,fingerprint,locator,rule)
);
CREATE INDEX material_state ON material_groups(state,subject);
CREATE TABLE material_fields (
    group_id TEXT NOT NULL REFERENCES material_groups(id) ON DELETE CASCADE,
    field TEXT NOT NULL,
    proposed TEXT NOT NULL,
    previous TEXT NOT NULL,
    PRIMARY KEY(group_id,field)
);
CREATE TABLE material_files (
    group_id TEXT NOT NULL REFERENCES material_groups(id) ON DELETE CASCADE,
    file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    PRIMARY KEY(group_id,file_id)
);
CREATE TABLE material_changes (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES material_groups(id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    prior TEXT NOT NULL,
    applied TEXT NOT NULL,
    delta TEXT NOT NULL,
    created INTEGER NOT NULL DEFAULT (unixepoch()),
    undone INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE showcase (
    record_id TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE,
    featured INTEGER NOT NULL DEFAULT 0,
    collected INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX one_feature ON showcase(featured) WHERE featured=1;
CREATE INDEX material_directory ON locations(root_id,path);
CREATE INDEX timeline_by_date ON events(date_value,record_id);
CREATE VIEW certified_facts AS
SELECT e.* FROM evidence e
WHERE e.review_state='verified' AND NOT EXISTS (
    SELECT 1 FROM evidence c WHERE c.record_id=e.record_id AND c.field=e.field AND c.value!=e.value
) AND NOT EXISTS (
    SELECT 1 FROM material_groups g JOIN material_fields p ON g.id=p.group_id
    WHERE g.subject=e.record_id AND p.field=e.field AND p.proposed!=e.value
      AND g.state IN ('open','deferred')
      AND EXISTS(SELECT 1 FROM locations l WHERE l.file_id=g.source AND l.state='available')
);
CREATE VIEW certified_works AS
SELECT r.id FROM records r WHERE r.kind IN ('award','paper','exhibit','achievement','experience','patent','publication','work')
 AND r.status!='archived'
 AND EXISTS(SELECT 1 FROM certified_facts e WHERE e.record_id=r.id AND
    CASE WHEN r.kind='award' THEN e.field IN ('level','grade','prize','award')
         WHEN r.kind IN ('paper','publication') THEN e.field IN ('stage','status','publication') AND e.value IN ('accepted','published','录用','已录用','发表','已发表')
         ELSE e.field IN ('title','role','contribution','result','achievement') END)
 AND NOT EXISTS(SELECT 1 FROM evidence e WHERE e.record_id=r.id AND
    EXISTS(SELECT 1 FROM evidence c WHERE c.record_id=e.record_id AND c.field=e.field AND c.value!=e.value))
 AND NOT EXISTS(SELECT 1 FROM evidence e WHERE e.record_id=r.id AND e.review_state='verified'
    AND NOT EXISTS(SELECT 1 FROM certified_facts q WHERE q.id=e.id));
