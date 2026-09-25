-- P2P 同步（无集中服务器场景）在本机 hw.db 侧需要的结构。
-- 背景：学校没有常开服务器，Host(HTTP)/Client 模式不可用，主线同步走局域网 P2P；
-- 每台老师电脑各自持一份 hw.db，跨机器的事件按班级隔离后在节点间同步。
-- 说明：sqlx::migrate! 用 _sqlx_migrations 表跟踪，本文件只跑一次，无需再写幂等判断。

-- ── 1) classes.class_uid：跨机器稳定的班级标识 ──
-- 本机 classes.id 是自增的：A 老师库里的 3 号班和 B 老师库里的 7 号班完全可能是
-- 同一个班（五(3)）。若用本机 class_id 认班，两台机器上同一个班对不上号，
-- 极端情况下还会把 A 的 3 号班和 B 的 3 号班错误地并成一个 —— 正是要防的"跨班串档"。
-- 因此 P2P 用 class_uid 认班：默认取班级名（如「五(3)」），同事之间把这一列对齐
-- 即可成为同一个班。留空时运行时回退到班级名，再回退到本机 local-{id}（仅单机）。
ALTER TABLE classes ADD COLUMN class_uid TEXT NOT NULL DEFAULT '';
UPDATE classes SET class_uid = trim(name) WHERE class_uid = '';

-- ── 2) p2p_seen_events：幂等闸门 ──
-- 同一 event_id 只应用一次。P2P 是"周期重传 + 多路径转发"，同一条事件必然被重复收到，
-- 没有这道闸门就会重复落库、重复触发预警。
CREATE TABLE IF NOT EXISTS p2p_seen_events (
    event_id   TEXT PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- ── 3) p2p_remote_events：远端成绩/缺交在本机的投影 ──
-- 预警引擎一边读本机 submissions（自己录的），一边读这张表（同事发来的），
-- 两边合起来才是这个班的完整情况。assignment_id 是**对端本机的作业 id**，
-- 只当去重与展示用，不能拿来反查本机 assignments。
CREATE TABLE IF NOT EXISTS p2p_remote_events (
    event_id       TEXT PRIMARY KEY,
    class_key      TEXT NOT NULL,
    student_number TEXT NOT NULL,
    assignment_id  TEXT NOT NULL DEFAULT '',
    subject        TEXT NOT NULL DEFAULT '',
    work_type      TEXT NOT NULL DEFAULT 'regular',
    kind           TEXT NOT NULL,              -- 'grade' | 'missing'
    score          REAL,
    max_score      REAL,
    author         TEXT NOT NULL,              -- 同事 PeerId
    teacher_name   TEXT NOT NULL DEFAULT '',   -- 同事昵称（来自上线宣告）
    occurred_at    TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS idx_p2p_remote_class
    ON p2p_remote_events (class_key, student_number);

-- ── 4) p2p_peers：同事名册（谁在线上、教哪些班） ──
-- 由上线宣告（Presence）事件填充，只用于状态栏显示与排障，不参与任何数据事实。
CREATE TABLE IF NOT EXISTS p2p_peers (
    peer_id      TEXT PRIMARY KEY,
    teacher_name TEXT NOT NULL DEFAULT '',
    class_keys   TEXT NOT NULL DEFAULT '',
    last_seen    TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
