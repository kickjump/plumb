-- Cases are stored whole, as contract JSON (schemas/case.schema.json).
CREATE TABLE cases (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  body TEXT NOT NULL
);

-- One row per distinct upload. `body` is the public Evidence record; `private_place` holds
-- the capture position read from metadata, which is never served.
CREATE TABLE evidence (
  sha256 TEXT PRIMARY KEY,
  case_id TEXT NOT NULL REFERENCES cases (id),
  received_at INTEGER NOT NULL,
  body TEXT NOT NULL,
  private_place TEXT
);
CREATE INDEX evidence_by_case ON evidence (case_id, received_at);

-- Claims added from posts and articles.
CREATE TABLE claims (
  case_id TEXT NOT NULL REFERENCES cases (id),
  id TEXT NOT NULL,
  received_at INTEGER NOT NULL,
  body TEXT NOT NULL,
  PRIMARY KEY (case_id, id)
);
