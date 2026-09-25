-- 002 白板快照：WhiteboardSaved 事件落库，供资源库回放/检索。

CREATE TABLE IF NOT EXISTS whiteboards (
    id           TEXT PRIMARY KEY,
    doc_id       TEXT NOT NULL,
    author       TEXT NOT NULL,
    content_json TEXT NOT NULL,
    created_at   TEXT NOT NULL
);
