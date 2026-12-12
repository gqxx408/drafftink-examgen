-- M6：L3 密文、append-only 审计与双人复核。
-- L3 明文不落库、不进事件、不进搜索索引；审计只有 INSERT/SELECT，
-- UPDATE/DELETE 由触发器拒绝（即便表 owner 也不能改）。

CREATE TABLE item_l3_secret (
  school_id  TEXT NOT NULL,
  stable_id  TEXT NOT NULL,
  key_id     TEXT NOT NULL,
  ciphertext BYTEA NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (school_id, stable_id)
);

CREATE TABLE audit_log (
  audit_id     TEXT PRIMARY KEY,
  school_id    TEXT NOT NULL,
  actor        TEXT NOT NULL,
  action       TEXT NOT NULL,
  subject      TEXT NOT NULL,
  payload_hash TEXT NOT NULL,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX idx_audit_cursor ON audit_log(school_id, audit_id);

REVOKE UPDATE, DELETE ON audit_log FROM PUBLIC;

CREATE OR REPLACE FUNCTION forbid_audit_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION 'audit_log is append-only';
END;
$$;

CREATE TRIGGER audit_log_append_only
  BEFORE UPDATE OR DELETE ON audit_log
  FOR EACH ROW EXECUTE FUNCTION forbid_audit_mutation();

CREATE TABLE review_approval (
  operation_id TEXT NOT NULL,
  school_id    TEXT NOT NULL,
  reviewer     TEXT NOT NULL,
  approved     BOOLEAN NOT NULL,
  reason       TEXT NOT NULL DEFAULT '',
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (operation_id, reviewer)
);
