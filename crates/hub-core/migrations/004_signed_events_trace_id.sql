-- 004 同步事件表新增 trace_id 列：跨节点全链路溯源。
--
-- signed_events 在 003 建表时缺 trace_id；离线补齐（periodic_resend）按此记录重建
-- SignedEvent 原样重传时必须带回同一 trace_id，否则补齐重传会断掉溯源链。
-- 既有存量行回填空串：兼容旧库升级；trace_from_event 遇空串视为新建即可。

ALTER TABLE signed_events ADD COLUMN trace_id TEXT NOT NULL DEFAULT '';