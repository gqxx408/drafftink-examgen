-- P3 共享任务队列：组卷任务持久化到 PostgreSQL，多实例部署可跨实例读写与取消。
-- §4 取消语义：cancel_requested 为原子取消标志，worker 在每个检查点读取并终止，
-- 同时清空 plan、progress 归零。

CREATE TABLE IF NOT EXISTS paper_task (
  task_id          TEXT PRIMARY KEY,
  school_id        TEXT NOT NULL,
  status           TEXT NOT NULL,
  progress         INT NOT NULL DEFAULT 0,
  plan             JSONB,
  error_code       TEXT,
  cancel_requested BOOLEAN NOT NULL DEFAULT false,
  created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
  finished_at      TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS paper_task_school_created_idx
  ON paper_task (school_id, created_at DESC);

ALTER TABLE paper_task ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON paper_task
  USING (school_id = current_setting('app.school_id', true))
  WITH CHECK (school_id = current_setting('app.school_id', true));
