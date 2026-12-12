-- 题库与组卷 PostgreSQL 初始 schema（设计文档 §5.3）
--
-- 设计决策：设计稿中 repo/item 使用 BIGSERIAL。这里改用 TEXT 主键，
-- 因为 stable_id / repo_id 要跨 Rust、Vue、Tauri 与能力卡券传递；
-- JS 对 64 位整数有精度风险，TEXT 主键让 API 路径与引用键保持一致。
-- 所有表都带 school_id：Repo 层强制拼入条件；RLS 见 0002_rls.sql（按需启用）。

CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE repo (
  id             TEXT PRIMARY KEY,
  school_id      TEXT NOT NULL,
  name           TEXT NOT NULL,
  default_branch TEXT NOT NULL DEFAULT 'main',
  UNIQUE (school_id, name)
);

CREATE TABLE item (
  stable_id    TEXT PRIMARY KEY,
  school_id    TEXT NOT NULL,
  repo_id      TEXT NOT NULL REFERENCES repo(id),
  current_blob TEXT NOT NULL,
  UNIQUE (repo_id, stable_id)
);
CREATE INDEX idx_item_repo ON item(repo_id);

-- 大文件不进 blob，只存对象存储 content_hash 与 MIME（Git LFS 思路）。
CREATE TABLE git_blob (
  hash       TEXT PRIMARY KEY,
  school_id  TEXT NOT NULL,
  kind       TEXT NOT NULL,
  content    JSONB NOT NULL,
  -- simple 是内置配置；试点期对比 zhparser / pgroonga 召回率后再切换。
  tsv        TSVECTOR GENERATED ALWAYS AS (to_tsvector('simple', content::text)) STORED,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX idx_blob_fts ON git_blob USING gin(tsv);
CREATE INDEX idx_blob_trgm ON git_blob USING gin((content::text) gin_trgm_ops);

CREATE TABLE git_tree (
  hash       TEXT PRIMARY KEY,
  school_id  TEXT NOT NULL,
  entries    JSONB NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE git_commit (
  hash          TEXT PRIMARY KEY,
  school_id     TEXT NOT NULL,
  repo_id       TEXT NOT NULL REFERENCES repo(id),
  tree_hash     TEXT NOT NULL REFERENCES git_tree(hash),
  parent_hashes TEXT[] NOT NULL DEFAULT '{}',
  author        TEXT NOT NULL,
  message       TEXT NOT NULL,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX idx_commit_repo_time ON git_commit(repo_id, created_at DESC);

CREATE TABLE git_ref (
  school_id   TEXT NOT NULL,
  repo_id     TEXT NOT NULL REFERENCES repo(id),
  name        TEXT NOT NULL,
  target_hash TEXT NOT NULL REFERENCES git_commit(hash),
  is_branch   BOOLEAN NOT NULL DEFAULT TRUE,
  protected   BOOLEAN NOT NULL DEFAULT FALSE,
  updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (repo_id, name)
);

CREATE TABLE git_reflog (
  id         BIGSERIAL PRIMARY KEY,
  school_id  TEXT NOT NULL,
  repo_id    TEXT NOT NULL REFERENCES repo(id),
  ref_name   TEXT NOT NULL,
  old_hash   TEXT,
  new_hash   TEXT NOT NULL,
  actor      TEXT NOT NULL,
  reason     TEXT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE merge_request (
  id         BIGSERIAL PRIMARY KEY,
  mr_id      TEXT NOT NULL UNIQUE,
  school_id  TEXT NOT NULL,
  repo_id    TEXT NOT NULL REFERENCES repo(id),
  source_ref TEXT NOT NULL,
  target_ref TEXT NOT NULL,
  status     TEXT NOT NULL,
  base_hash  TEXT,
  author     TEXT NOT NULL,
  reviewer   TEXT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE merge_conflict (
  mr_id       TEXT NOT NULL REFERENCES merge_request(mr_id),
  school_id   TEXT NOT NULL,
  stable_id   TEXT NOT NULL,
  json_pointer TEXT NOT NULL,
  base_value  JSONB,
  ours_value  JSONB,
  theirs_value JSONB,
  resolution  JSONB,
  resolved    BOOLEAN NOT NULL DEFAULT FALSE,
  PRIMARY KEY (mr_id, stable_id, json_pointer)
);

CREATE TABLE formula_asset (
  asset_id          TEXT PRIMARY KEY,
  school_id         TEXT NOT NULL,
  content_hash      TEXT NOT NULL,
  latex             TEXT NOT NULL,
  svg_ref           TEXT NOT NULL,
  source_mistake_id TEXT NOT NULL,
  reviewed_by       TEXT NOT NULL,
  reviewed_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- CTT 质量回写：grade.updated 事件明细走同步 API，这里只留统计值。
CREATE TABLE item_stats (
  school_id     TEXT NOT NULL,
  stable_id     TEXT NOT NULL,
  used_count    INT NOT NULL DEFAULT 0,
  minutes       INT NOT NULL DEFAULT 5,
  correct_rate  DOUBLE PRECISION NOT NULL DEFAULT 0,
  discrimination DOUBLE PRECISION NOT NULL DEFAULT 0,
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (school_id, stable_id)
);
