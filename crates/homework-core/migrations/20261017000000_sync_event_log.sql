-- 桌面端 → 手机端 TCP 同步（phone↔desktop）的「增量拉取源」。
--
-- 桌面把每一条本地发布的成绩/缺交 SignedEvent 落到这里，seq 单调自增；
-- 手机端 SyncClient 用 since_seq 增量拉取（规格：TCP同步协议实施提示词.md §5）。
-- 桌面↔桌面走 libp2p gossipsub（pub/sub），没有 seq 有序日志；这张表专门服务
-- 「手机增量拉取」这一条路径，与 gossipsub 互不干扰。
--
-- 单教师桌面 + 手机 1:1 配对，故 teacher_id 只做多教师兼容与数据隔离，不影响主键 seq。
-- 单教师场景下 EventSource 始终按本机 teacher_id 服务，等价于「整张表即本机事件」。
CREATE TABLE IF NOT EXISTS sync_event_log (
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    teacher_id   INTEGER NOT NULL,
    event_id     TEXT    NOT NULL,
    payload_json TEXT    NOT NULL,   -- 整条 SignedEvent 的 JSON（含 Ed25519 签名，可原样回放）
    author       TEXT    NOT NULL,   -- 本机 PeerId
    ts           TEXT    NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (event_id)
);
CREATE INDEX IF NOT EXISTS idx_sync_event_log_teacher_seq
    ON sync_event_log (teacher_id, seq);
