-- M2：试卷卡与不可变快照。paper 保存 plan JSONB，按 (paperId, commit, sid)
-- 三元组可重放导出；卡券签发留痕，撤销状态仍以 drafftink-id 为准。

CREATE TABLE paper (
  paper_id    TEXT PRIMARY KEY,
  school_id   TEXT NOT NULL,
  repo_id     TEXT NOT NULL REFERENCES repo(id),
  commit_hash TEXT NOT NULL REFERENCES git_commit(hash),
  ref_name    TEXT NOT NULL,
  sid         TEXT NOT NULL,
  seed        BIGINT NOT NULL,
  doc_hash    TEXT NOT NULL,
  object_key  TEXT NOT NULL,
  blueprint   JSONB NOT NULL,
  plan        JSONB NOT NULL,
  questions   JSONB NOT NULL,
  created_by  TEXT NOT NULL,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX idx_paper_ref ON paper(school_id, paper_id, commit_hash, sid);

CREATE TABLE capability_audit (
  jti         TEXT PRIMARY KEY,
  school_id   TEXT NOT NULL,
  paper_id    TEXT NOT NULL REFERENCES paper(paper_id),
  actor       TEXT NOT NULL,
  audience    TEXT NOT NULL,
  expires_at  TIMESTAMPTZ NOT NULL,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  revoked_at  TIMESTAMPTZ
);
CREATE INDEX idx_capability_audit_paper ON capability_audit(school_id, paper_id);
