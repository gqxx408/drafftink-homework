-- 003 同步事件表：P2P(SchoolHub) 层追加式事件的幂等去重与离线补齐。
--
-- 事件是 append-only 的：event_id 唯一去重，重复接收直接跳过（INSERT OR IGNORE）。
-- payload / signature 存为 JSON / hex 文本，供重传补齐时原样重建 SignedEvent。

CREATE TABLE IF NOT EXISTS signed_events (
    event_id    TEXT PRIMARY KEY,          -- Uuid 文本，幂等去重键
    author      TEXT NOT NULL,             -- 作者 PeerId
    timestamp   TEXT NOT NULL,             -- RFC3339
    public_key  TEXT NOT NULL,             -- 作者 Ed25519 公钥（protobuf，hex）
    payload     TEXT NOT NULL,             -- EventPayload 的 serde_json 序列化
    signature   TEXT NOT NULL,             -- Ed25519 签名（hex）
    received_at TEXT NOT NULL              -- 本节点落地时间（RFC3339）
);

-- 补齐/重传按时间排序取最近 N 条，走时间戳索引。
CREATE INDEX IF NOT EXISTS idx_signed_events_ts ON signed_events(timestamp);