-- 可选：在应用连接串可设置 app.school_id 时启用行级安全。
-- 默认不启用，因为 Repo 层已在每条 SQL 中强制拼入 school_id；
-- 双引号内设置由服务端在获取连接后执行：SET LOCAL app.school_id = '<scope.school_id>'。
--
-- 注意：本脚本必须在 0001_init.sql / 0003_papers.sql / 0005_outbox.sql / 0007_security.sql / 0009_knowledge.sql 之后执行；启用后所有查询都必须带
-- app.school_id，否则默认拒绝（空字符串不等于任何 school_id）。

ALTER TABLE repo ENABLE ROW LEVEL SECURITY;
ALTER TABLE item ENABLE ROW LEVEL SECURITY;
ALTER TABLE git_blob ENABLE ROW LEVEL SECURITY;
ALTER TABLE git_tree ENABLE ROW LEVEL SECURITY;
ALTER TABLE git_commit ENABLE ROW LEVEL SECURITY;
ALTER TABLE git_ref ENABLE ROW LEVEL SECURITY;
ALTER TABLE git_reflog ENABLE ROW LEVEL SECURITY;
ALTER TABLE merge_request ENABLE ROW LEVEL SECURITY;
ALTER TABLE merge_conflict ENABLE ROW LEVEL SECURITY;
ALTER TABLE formula_asset ENABLE ROW LEVEL SECURITY;
ALTER TABLE item_stats ENABLE ROW LEVEL SECURITY;
ALTER TABLE paper ENABLE ROW LEVEL SECURITY;
ALTER TABLE capability_audit ENABLE ROW LEVEL SECURITY;
ALTER TABLE event_outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE item_l3_secret ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_log ENABLE ROW LEVEL SECURITY;
ALTER TABLE review_approval ENABLE ROW LEVEL SECURITY;
ALTER TABLE knowledge_node ENABLE ROW LEVEL SECURITY;

DO $$
DECLARE
  table_name TEXT;
BEGIN
  FOREACH table_name IN ARRAY ARRAY[
    'repo', 'item', 'git_blob', 'git_tree', 'git_commit', 'git_ref',
    'git_reflog', 'merge_request', 'merge_conflict', 'formula_asset', 'item_stats',
    'paper', 'capability_audit', 'event_outbox',
    'item_l3_secret', 'audit_log', 'review_approval', 'knowledge_node'
  ] LOOP
    EXECUTE format(
      'CREATE POLICY tenant_isolation ON %I USING (school_id = current_setting(''app.school_id'', true))',
      table_name
    );
  END LOOP;
END $$;

-- merge_conflict 与 git_ref 等在 RLS 下仍需 join 到主表；策略作用于每张表自身。
