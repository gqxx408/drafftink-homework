-- 006 全局敏感读/导出审计：只追加不可改。
-- 校验口径与 drafftink-contracts::AuditEvent 一致：操作者、动作、对象、时间、结果、明细。
-- SQLite 触发器在数据库层拒绝 UPDATE/DELETE，应用侧无法绕过或抹除留痕。
CREATE TABLE IF NOT EXISTS audit_log (
    id          TEXT PRIMARY KEY,
    occurred_at TEXT NOT NULL,          -- RFC3339
    actor       TEXT NOT NULL,          -- 操作者主体 ID
    action      TEXT NOT NULL,          -- 稳定动作名，如 analytics.view_class
    target      TEXT NOT NULL,          -- 对象，如 class:12 / student:34
    result      TEXT NOT NULL DEFAULT 'ok',
    detail      TEXT
);
CREATE INDEX IF NOT EXISTS idx_audit_occurred ON audit_log(occurred_at DESC);
CREATE INDEX IF NOT EXISTS idx_audit_actor ON audit_log(actor, occurred_at DESC);
CREATE INDEX IF NOT EXISTS idx_audit_target ON audit_log(target, occurred_at DESC);
CREATE TRIGGER IF NOT EXISTS audit_no_update BEFORE UPDATE ON audit_log
BEGIN SELECT RAISE(ABORT, 'audit_log is append-only'); END;
CREATE TRIGGER IF NOT EXISTS audit_no_delete BEFORE DELETE ON audit_log
BEGIN SELECT RAISE(ABORT, 'audit_log is append-only'); END;
