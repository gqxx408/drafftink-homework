-- 001 初始化：校本数据中枢基础表结构。

-- 学生画像（简化存 JSON，scores/tags/class_id 等都打包在 profile_json）
CREATE TABLE IF NOT EXISTS students (
    id            TEXT PRIMARY KEY,
    profile_json  TEXT NOT NULL DEFAULT '{}'
);

-- 教师批注（独立于 profile_json，便于按可见范围查询）
CREATE TABLE IF NOT EXISTS notes (
    id          TEXT PRIMARY KEY,
    student_id  TEXT NOT NULL,
    author      TEXT NOT NULL,
    subject     TEXT,
    content     TEXT NOT NULL,
    visibility  TEXT NOT NULL DEFAULT 'Private',
    created_at  TEXT NOT NULL,
    FOREIGN KEY (student_id) REFERENCES students(id)
);

-- 预警（规则引擎产物）
CREATE TABLE IF NOT EXISTS warnings (
    id               TEXT PRIMARY KEY,
    student_id       TEXT NOT NULL,
    rule_id          TEXT,
    signals_json     TEXT NOT NULL DEFAULT '[]',
    severity         TEXT NOT NULL,
    status           TEXT NOT NULL DEFAULT 'Open',
    created_at       TEXT NOT NULL,
    acknowledged_by  TEXT,
    FOREIGN KEY (student_id) REFERENCES students(id)
);

-- 预警规则（可动态配置，`enabled` 控制是否生效）
CREATE TABLE IF NOT EXISTS warning_rules (
    id                  TEXT PRIMARY KEY,
    name                TEXT NOT NULL,
    conditions_json     TEXT NOT NULL,
    time_window_hours   INTEGER NOT NULL DEFAULT 336,
    severity            TEXT NOT NULL DEFAULT 'Medium',
    enabled             INTEGER NOT NULL DEFAULT 1
);

-- 用户（简单版，生产可接 LDAP/OAuth）
CREATE TABLE IF NOT EXISTS users (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL DEFAULT 'Teacher',  -- Teacher / HeadTeacher / Admin
    subjects      TEXT,                             -- JSON array，教的科目
    class_ids     TEXT                              -- JSON array，负责的班级
);