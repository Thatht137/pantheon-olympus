CREATE TABLE questions (
    record_id TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE,
    blocker TEXT NOT NULL DEFAULT '',
    required TEXT NOT NULL DEFAULT '',
    revisit_on TEXT,
    next_step TEXT NOT NULL DEFAULT ''
);
CREATE TABLE review_sources (
    root_id TEXT PRIMARY KEY REFERENCES roots(id) ON DELETE CASCADE
);
CREATE TABLE revisit_clues (
    id TEXT PRIMARY KEY,
    question TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    condition TEXT NOT NULL,
    file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    version TEXT NOT NULL,
    locator TEXT NOT NULL,
    excerpt TEXT NOT NULL,
    assessment TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK(state IN ('pending','irrelevant','deferred','used')),
    revisit_after INTEGER,
    created INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE(question,condition,file_id,version)
);
CREATE INDEX revisit_state ON revisit_clues(state,question);
CREATE TABLE attempts (
    event_id TEXT PRIMARY KEY REFERENCES events(id) ON DELETE CASCADE,
    question TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    body TEXT NOT NULL,
    condition TEXT NOT NULL DEFAULT '',
    clue TEXT REFERENCES revisit_clues(id) ON DELETE SET NULL,
    created INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX attempts_by_question ON attempts(question,created);
CREATE TABLE attempt_drafts (
    question TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE,
    body TEXT NOT NULL,
    clue TEXT REFERENCES revisit_clues(id) ON DELETE SET NULL
);
CREATE TABLE link_notes (
    from_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    to_id TEXT NOT NULL,
    basis TEXT NOT NULL,
    PRIMARY KEY(from_id,relation,to_id),
    FOREIGN KEY(from_id,relation,to_id) REFERENCES links(from_id,relation,to_id) ON DELETE CASCADE
);
CREATE INDEX dated_events ON events(record_id,kind);
CREATE INDEX by_kind_date ON records(kind,created_at);
