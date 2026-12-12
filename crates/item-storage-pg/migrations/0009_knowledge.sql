-- P0：多级知识点树（章 → 节 → 考点）。path 用 '/' 分隔，与组卷 KnowledgeQuota.path 一致。
-- 树形不变量（唯一 path、parent 同校、无环）由 domain::validate_tree 在写入前校验。

CREATE TABLE knowledge_node (
  school_id    TEXT NOT NULL,
  node_id      TEXT NOT NULL,
  parent_id    TEXT,
  label        TEXT NOT NULL,
  path         TEXT NOT NULL,
  textbook_tag TEXT,
  sort_order   INT NOT NULL DEFAULT 0,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (school_id, node_id),
  UNIQUE (school_id, path)
);
CREATE INDEX idx_knowledge_parent ON knowledge_node(school_id, parent_id);
