-- 预警缓存：同一中枢预警在本机只保留一行。
-- 中枢的 warning.id 全局唯一，这里就让 warning_id 唯一，方便用 ON CONFLICT 做 UPSERT。
CREATE UNIQUE INDEX IF NOT EXISTS uq_local_warnings_warning_id
    ON local_warnings (warning_id);