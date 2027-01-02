-- 007 角色时间窗 / 学期边界。
-- 任课老师换届后，旧学期授权自动过期：上届班级从列表中隐藏，直访降级为只读。
-- subject_key 与登录认证源一致：中枢库模式=users.id，PG 模式=users.username。
CREATE TABLE IF NOT EXISTS role_assignments (
    id          TEXT PRIMARY KEY,
    subject_key TEXT NOT NULL,
    role        TEXT NOT NULL,          -- Teacher / HeadTeacher / Admin
    semester    TEXT NOT NULL,          -- 对应 classes.semester
    valid_from  TEXT NOT NULL,          -- YYYY-MM-DD（含）
    valid_until TEXT,                   -- YYYY-MM-DD（含），NULL=长期有效
    created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_role_assignments_subject
    ON role_assignments(subject_key, valid_from, valid_until);
CREATE INDEX IF NOT EXISTS idx_role_assignments_semester
    ON role_assignments(semester);

-- users 表加角色时间窗列（存量账号无时间窗=长期有效，保持向后兼容）。
ALTER TABLE users ADD COLUMN semester TEXT;
ALTER TABLE users ADD COLUMN role_valid_from TEXT;
ALTER TABLE users ADD COLUMN role_valid_until TEXT;
