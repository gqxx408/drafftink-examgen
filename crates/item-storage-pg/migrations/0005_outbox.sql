-- M4：本地 outbox。event_id 唯一保证幂等；seq 是投递游标；
-- depends_on 中任一事件未确认时，该事件暂不投递（因果依赖暂存）。

CREATE TABLE event_outbox (
  seq            BIGSERIAL PRIMARY KEY,
  event_id       TEXT NOT NULL UNIQUE,
  school_id      TEXT NOT NULL,
  topic          TEXT NOT NULL,
  schema_version INT NOT NULL,
  occurred_at    TIMESTAMPTZ NOT NULL,
  actor          JSONB NOT NULL,
  payload        JSONB NOT NULL,
  depends_on     TEXT[] NOT NULL DEFAULT '{}',
  acked_at       TIMESTAMPTZ,
  created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX idx_outbox_pending ON event_outbox(school_id, seq) WHERE acked_at IS NULL;

-- M3 硬约束：数据库层也拒绝未校对 / 占位公式，防止绕过 API 写入。
ALTER TABLE formula_asset
  ADD CONSTRAINT formula_asset_reviewed
  CHECK (reviewed_by <> '' AND latex NOT LIKE '%$$?$$%');
