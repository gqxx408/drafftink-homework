-- 教师评语（学期寄语）：报告里唯一一段「由人写」的文字，其余全部是算出来的。
-- 录入粒度（用户 2026-10-03 拍板）：点某个学生单独写，不做整班批量面板。
--
-- 唯一键是 (student_id, semester) 而**不带 class_id**：学生换班后评语要跟着走，
-- 换班级不该把一学期的评语清空；class_id 只作为归属标记，供鉴权与 P2P 按班过滤。
-- kind 本期恒为 'teacher'（只有一个入口），将来若开「自我反思 / 家长反馈」两条，
-- 只需给本表再建一个 (student_id, semester, kind) 的唯一索引并放开 kind 入参，
-- 不必改表结构。
CREATE TABLE IF NOT EXISTS teacher_comments (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    class_id   INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    semester   TEXT NOT NULL,
    kind       TEXT NOT NULL DEFAULT 'teacher',
    text       TEXT NOT NULL,
    author     TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (student_id, semester)
);
CREATE INDEX IF NOT EXISTS idx_teacher_comments_class_semester
    ON teacher_comments (class_id, semester);
