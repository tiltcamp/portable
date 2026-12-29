//! The shape of the database, and how older ones are brought up to date.

/// Goes up by one with each release that changes the shape.
pub const VERSION: i64 = 6;

/// A new database. Older ones end up the same, by way of [`UPGRADES`].
pub const SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;

-- Portable's own settings, as JSON.
CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;

-- The AI apps that have been given access.
CREATE TABLE apps (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    scopes       TEXT NOT NULL,
    token_hash   BLOB NOT NULL UNIQUE,
    created_at   TEXT NOT NULL,
    last_used_at TEXT,
    revoked_at   TEXT
) STRICT;

-- Append-only history. `memories` is the current state derived from it, which
-- is what makes undo and sync work. A memory changed on two computers at once
-- has two branches, until a later change follows one and ends the others.
CREATE TABLE revisions (
    id          TEXT PRIMARY KEY,
    memory_id   TEXT NOT NULL,
    parent_id   TEXT REFERENCES revisions(id),
    project     TEXT,
    title       TEXT NOT NULL,
    summary     TEXT NOT NULL,
    body        TEXT NOT NULL,
    keywords    TEXT NOT NULL DEFAULT '',
    pinned      INTEGER NOT NULL DEFAULT 0,
    deleted     INTEGER NOT NULL,
    author_id   TEXT NOT NULL,
    author      TEXT NOT NULL,
    -- The change it was part of, if dreaming made it. That may be gone, since
    -- erasing a memory also erases what was said about it. 0 if it was made on
    -- another computer.
    dream_item  INTEGER,
    device_id   TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    -- The branches it ended, other than its parent's, as a JSON list.
    ended       TEXT NOT NULL DEFAULT '[]'
) STRICT;
CREATE INDEX revisions_by_memory ON revisions(memory_id, id);
CREATE INDEX revisions_by_dream_item ON revisions(dream_item) WHERE dream_item IS NOT NULL;

-- `number` is an explicit column because SQLite may renumber hidden ones, and
-- the search index files each memory under it.
CREATE TABLE memories (
    number     INTEGER PRIMARY KEY,
    id         TEXT NOT NULL UNIQUE,
    revision   TEXT NOT NULL REFERENCES revisions(id),
    project    TEXT,
    title      TEXT NOT NULL,
    summary    TEXT NOT NULL,
    body       TEXT NOT NULL,
    -- Other words someone might search for.
    keywords   TEXT NOT NULL DEFAULT '',
    -- Always in the index.
    pinned     INTEGER NOT NULL DEFAULT 0,
    deleted    INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX memories_by_project ON memories(deleted, project, updated_at DESC);

-- Erasing removes a memory's text for good. The id stays so that a computer
-- that missed the erasure can't bring the memory back.
CREATE TABLE erased (memory_id TEXT PRIMARY KEY, erased_at TEXT NOT NULL) STRICT;

CREATE VIRTUAL TABLE memories_fts USING fts5(
    title, summary, body, keywords, tokenize = 'porter unicode61'
);
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);

CREATE TABLE dreams (
    id         TEXT PRIMARY KEY,
    -- Which AI did the thinking. Empty if it failed.
    ai         TEXT NOT NULL,
    -- When it was shown the memories, as an id. NULL if it failed.
    as_of      TEXT,
    error      TEXT,
    created_at TEXT NOT NULL
) STRICT;
-- Each change it made, or question it has. Numbers are never used again, as
-- `revisions` refers to them.
CREATE TABLE dream_items (
    number    INTEGER PRIMARY KEY AUTOINCREMENT,
    dream_id  TEXT NOT NULL REFERENCES dreams(id),
    kind      TEXT NOT NULL,
    text      TEXT NOT NULL,
    undone_at TEXT,
    -- For questions: what the user said, or empty if they dismissed it.
    answer    TEXT,
    -- When they said it, as an id.
    answer_id TEXT,
    used      INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE dream_subjects (
    item      INTEGER NOT NULL REFERENCES dream_items(number) ON DELETE CASCADE,
    memory_id TEXT NOT NULL,
    PRIMARY KEY (item, memory_id)
) STRICT;
CREATE INDEX dream_subjects_by_memory ON dream_subjects(memory_id);

-- Which app used which tool of another server.
CREATE TABLE tool_uses (
    id          TEXT PRIMARY KEY,
    app         TEXT NOT NULL,
    server      TEXT NOT NULL,
    tool        TEXT NOT NULL,
    error       TEXT,
    finished_at TEXT,
    created_at  TEXT NOT NULL
) STRICT;
CREATE INDEX tool_uses_by_time ON tool_uses(created_at);

-- What other computers may lack, in the order it happened here: each one asks
-- for whatever comes after the last number it saw. `subject` is an id, and
-- `arrived` is a time-ordered one, for telling what dreaming has seen.
CREATE TABLE log (
    number  INTEGER PRIMARY KEY AUTOINCREMENT,
    kind    TEXT NOT NULL,
    subject TEXT NOT NULL,
    arrived TEXT NOT NULL,
    UNIQUE (kind, subject)
) STRICT;

-- The user's other computers.
CREATE TABLE computers (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    added_at   TEXT NOT NULL,
    removed_at TEXT,
    -- The last number of its log that was seen here.
    seen       INTEGER NOT NULL DEFAULT 0,
    synced_at  TEXT
) STRICT;
";

/// The first version that anyone kept memories in.
pub const OLDEST: i64 = 2;

/// Each brings a database to the version it is listed with. Never edit one
/// that has been released.
pub const UPGRADES: &[(i64, &str)] = &[(3, TO_3), (4, TO_4), (5, TO_5), (6, TO_6)];

const TO_3: &str = "
CREATE TABLE numbered (
    number     INTEGER PRIMARY KEY,
    id         TEXT NOT NULL UNIQUE,
    revision   TEXT NOT NULL REFERENCES revisions(id),
    project    TEXT,
    title      TEXT NOT NULL,
    summary    TEXT NOT NULL,
    body       TEXT NOT NULL,
    deleted    INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
INSERT INTO numbered (id, revision, project, title, summary, body, deleted,
                      updated_by, created_at, updated_at)
    SELECT id, revision, project, title, summary, body, deleted,
           updated_by, created_at, updated_at FROM memories ORDER BY id;
DROP TABLE memories;
ALTER TABLE numbered RENAME TO memories;
CREATE INDEX memories_by_project ON memories(deleted, project, updated_at DESC);

DROP TABLE memories_fts;
CREATE VIRTUAL TABLE memories_fts USING fts5(
    title, summary, body, tokenize = 'porter unicode61'
);
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);
INSERT INTO memories_fts (rowid, title, summary, body)
    SELECT number, title, summary, body FROM memories WHERE deleted = 0;
";

const TO_4: &str = "
ALTER TABLE revisions ADD COLUMN keywords TEXT NOT NULL DEFAULT '';
ALTER TABLE revisions ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
ALTER TABLE revisions ADD COLUMN dream_item INTEGER;
ALTER TABLE revisions RENAME COLUMN client_id TO author_id;
ALTER TABLE revisions RENAME COLUMN client_name TO author;
CREATE INDEX revisions_by_dream_item ON revisions(dream_item) WHERE dream_item IS NOT NULL;
ALTER TABLE memories ADD COLUMN keywords TEXT NOT NULL DEFAULT '';
ALTER TABLE memories ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
ALTER TABLE clients RENAME TO apps;
UPDATE apps SET scopes = json_insert(scopes, '$[#]', 'tools:use')
    WHERE scopes LIKE '%memory:write%';

DROP TABLE memories_fts;
CREATE VIRTUAL TABLE memories_fts USING fts5(
    title, summary, body, keywords, tokenize = 'porter unicode61'
);
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);
INSERT INTO memories_fts (rowid, title, summary, body, keywords)
    SELECT number, title, summary, body, keywords FROM memories WHERE deleted = 0;

CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
CREATE TABLE dreams (
    id         TEXT PRIMARY KEY,
    ai         TEXT NOT NULL,
    as_of      TEXT,
    error      TEXT,
    created_at TEXT NOT NULL
) STRICT;
CREATE TABLE dream_items (
    number    INTEGER PRIMARY KEY AUTOINCREMENT,
    dream_id  TEXT NOT NULL REFERENCES dreams(id),
    kind      TEXT NOT NULL,
    text      TEXT NOT NULL,
    undone_at TEXT,
    answer    TEXT,
    answer_id TEXT,
    used      INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE dream_subjects (
    item      INTEGER NOT NULL REFERENCES dream_items(number) ON DELETE CASCADE,
    memory_id TEXT NOT NULL,
    PRIMARY KEY (item, memory_id)
) STRICT;
CREATE INDEX dream_subjects_by_memory ON dream_subjects(memory_id);
";

const TO_5: &str = "
CREATE TABLE tool_uses (
    id          TEXT PRIMARY KEY,
    app         TEXT NOT NULL,
    server      TEXT NOT NULL,
    tool        TEXT NOT NULL,
    error       TEXT,
    finished_at TEXT,
    created_at  TEXT NOT NULL
) STRICT;
CREATE INDEX tool_uses_by_time ON tool_uses(created_at);
";

const TO_6: &str = "
ALTER TABLE revisions ADD COLUMN ended TEXT NOT NULL DEFAULT '[]';
CREATE TABLE log (
    number  INTEGER PRIMARY KEY AUTOINCREMENT,
    kind    TEXT NOT NULL,
    subject TEXT NOT NULL,
    arrived TEXT NOT NULL,
    UNIQUE (kind, subject)
) STRICT;

CREATE TABLE computers (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    added_at   TEXT NOT NULL,
    removed_at TEXT,
    seen       INTEGER NOT NULL DEFAULT 0,
    synced_at  TEXT
) STRICT;
INSERT INTO log (kind, subject, arrived) SELECT 'revision', id, id FROM revisions ORDER BY rowid;
INSERT INTO log (kind, subject, arrived) SELECT 'erased', memory_id, '' FROM erased;
INSERT INTO log (kind, subject, arrived)
    SELECT 'tidied', id, '' FROM revisions
    WHERE dream_item IS NULL AND id <= (SELECT max(as_of) FROM dreams);
";
