CREATE TABLE IF NOT EXISTS hist.history (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    ts          TEXT    NOT NULL,
    kind        TEXT    NOT NULL DEFAULT 'text',
    source_lang TEXT    NOT NULL DEFAULT '',
    target_lang TEXT    NOT NULL DEFAULT '',
    model       TEXT    NOT NULL DEFAULT '',
    source_text TEXT    NOT NULL DEFAULT '',
    result_text TEXT    NOT NULL DEFAULT '',
    image_thumb BLOB,
    elapsed_ms  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS hist.idx_history_ts ON history(ts DESC);
CREATE TABLE IF NOT EXISTS hist.history_context (
    history_id INTEGER PRIMARY KEY,
    requested_model TEXT NOT NULL,
    instruction TEXT NOT NULL,
    image_digest TEXT NOT NULL,
    cached INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS hist.delete_history_context AFTER DELETE ON history
BEGIN
    DELETE FROM history_context WHERE history_id = OLD.id;
END;
CREATE TABLE IF NOT EXISTS hist.image_previews (
    history_id INTEGER PRIMARY KEY,
    jpeg BLOB NOT NULL
);
CREATE TRIGGER IF NOT EXISTS hist.delete_image_preview AFTER DELETE ON history
BEGIN
    DELETE FROM image_previews WHERE history_id = OLD.id;
END;


CREATE TABLE IF NOT EXISTS jobs.batch_jobs (
    job_id        TEXT PRIMARY KEY,
    title         TEXT NOT NULL DEFAULT '',
    parser_id     TEXT NOT NULL DEFAULT '',
    files         TEXT NOT NULL DEFAULT '[]',
    source_lang   TEXT NOT NULL DEFAULT 'auto',
    target_lang   TEXT NOT NULL DEFAULT 'zh',
    model         TEXT NOT NULL DEFAULT '',
    glossary_group TEXT,
    export_mode   TEXT NOT NULL DEFAULT 'bilingual',
    status        TEXT NOT NULL DEFAULT 'pending',
    total         INTEGER NOT NULL DEFAULT 0,
    done          INTEGER NOT NULL DEFAULT 0,
    failed        INTEGER NOT NULL DEFAULT 0,
    created_at    REAL NOT NULL DEFAULT 0,
    updated_at    REAL NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS jobs.batch_units (
    job_id          TEXT NOT NULL,
    unit_index      INTEGER NOT NULL,
    source_text     TEXT NOT NULL DEFAULT '',
    image_path      TEXT,
    context_hint    TEXT NOT NULL DEFAULT '',
    meta_json       TEXT NOT NULL DEFAULT '{}',
    translated_text TEXT NOT NULL DEFAULT '',
    status          TEXT NOT NULL DEFAULT 'pending',
    error_msg       TEXT NOT NULL DEFAULT '',
    warn            TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (job_id, unit_index)
);

CREATE INDEX IF NOT EXISTS jobs.idx_units_status ON batch_units (job_id, status);


CREATE TABLE IF NOT EXISTS proxy.responses (
    key        TEXT PRIMARY KEY,
    model      TEXT NOT NULL DEFAULT '',
    payload    TEXT NOT NULL,
    created_at REAL NOT NULL,
    last_used  REAL NOT NULL,
    hits       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS proxy.idx_responses_used ON responses(last_used);

CREATE TABLE IF NOT EXISTS jobs.documents (
  job_id TEXT PRIMARY KEY, original TEXT NOT NULL, options TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS jobs.images (
  job_id TEXT, unit_index INTEGER, data_url TEXT NOT NULL,
  PRIMARY KEY(job_id,unit_index)
);
-- 2.x kept the translation units and paths but no copy of the original file.
INSERT OR IGNORE INTO jobs.documents(job_id,original,options)
SELECT job_id,'',json_object('legacy',1,'source',source_lang,'target',target_lang,
    'model',model,'group',coalesce(glossary_group,'*'))
FROM jobs.batch_jobs;
UPDATE batch_units SET status=CASE WHEN warn<>'' THEN 'done' ELSE 'pending' END WHERE status='running';
UPDATE batch_jobs SET status='paused' WHERE status='running';
