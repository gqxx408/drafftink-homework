-- 数据库迁移：SQLite 单文件库 + 多老师账户。
-- sqlx 启动时会自动按文件名时间顺序执行这里的所有语句，并用 _sqlx_migrations 表跟踪只跑一次。

-- 用户表：每位老师一个账号，密码只存 bcrypt 哈希，绝不存明文。
CREATE TABLE IF NOT EXISTS users (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    username      TEXT UNIQUE NOT NULL,
    password_hash TEXT NOT NULL,
    display_name  TEXT NOT NULL,
    created_at    TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- 班级表：每个班都归属一位老师（teacher_id）。老师删号 → 级联删掉他的班级。
CREATE TABLE IF NOT EXISTS classes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    teacher_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    semester   TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- 学生表：学号在同一班里唯一（同一个学号出现在不同班是允许的）。
CREATE TABLE IF NOT EXISTS students (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    class_id       INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    student_number TEXT NOT NULL,
    name           TEXT NOT NULL,
    UNIQUE (class_id, student_number)
);

-- 作业表：沿用原工程列名 date/subject/title（和历史代码/界面一致），不改成 assigned_date。
-- date 为 'YYYY-MM-DD' 文本；subject 仍在界面展示，故保留该列。
CREATE TABLE IF NOT EXISTS assignments (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    class_id   INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    date       TEXT NOT NULL,
    subject    TEXT NOT NULL DEFAULT '',
    title      TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- 提交记录表：同一张作业 × 同一个学生只有一行。
-- score 沿用 TEXT（可存数字或 A/B/C 等级）；hub_synced 标记是否已同步到中枢（为兼容旧库保留）。
CREATE TABLE IF NOT EXISTS submissions (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    assignment_id     INTEGER NOT NULL REFERENCES assignments(id) ON DELETE CASCADE,
    student_id        INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    status            TEXT NOT NULL DEFAULT '未交',
    score             TEXT,
    correction_status TEXT NOT NULL DEFAULT '无需订正',
    wrong_questions   TEXT,
    hub_synced        INTEGER NOT NULL DEFAULT 0,
    UNIQUE (assignment_id, student_id)
);

-- 预警表：把中枢下发的预警缓存在本机，方便断网也能看、也能按老师隔离。
CREATE TABLE IF NOT EXISTS local_warnings (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    warning_id TEXT,
    reason     TEXT,
    severity   TEXT,
    status     TEXT NOT NULL DEFAULT 'Open',
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);