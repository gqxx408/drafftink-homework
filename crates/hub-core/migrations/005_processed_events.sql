-- 005 外部事件幂等去重表：跨产品事件（如 admin 的 grade.published）按契约 event_id 去重。
--
-- 拉取式/重试式投递必然重复，重复消费不得重复计分或重复触发预警。
-- 与 signed_events（P2P 通道）分离：本表记录的是经 HTTP 入口导入的外部契约事件。
CREATE TABLE IF NOT EXISTS processed_events (
    event_id     TEXT PRIMARY KEY,          -- 契约 EventEnvelope.event_id
    topic        TEXT NOT NULL,             -- EventKind::topic()
    payload_hash TEXT NOT NULL,             -- 事件正文指纹，便于排查同 id 异内容
    processed_at TEXT NOT NULL              -- RFC3339
);
