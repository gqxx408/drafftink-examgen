-- P3 质量分回写闭环：item_stats 按事件幂等写入。
-- 每次回流事件（如 grade.updated）的 event_id 只生效一次，重放不会重复累加 used_count。
CREATE TABLE IF NOT EXISTS item_stats_event (
  school_id  TEXT NOT NULL,
  event_id   TEXT NOT NULL,
  applied_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (school_id, event_id)
);

ALTER TABLE item_stats_event ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON item_stats_event
  USING (school_id = current_setting('app.school_id', true))
  WITH CHECK (school_id = current_setting('app.school_id', true));
