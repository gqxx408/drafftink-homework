-- ============================================================================
-- setup.sql —— 手动初始化数据库（安排老师第一次部署用）
-- ============================================================================
-- 用法：
--   1) 先建库：  createdb -h localhost -U postgres drafftink_homework
--   2) 再套这个文件：psql -h localhost -U postgres -d drafftink_homework -f setup.sql
-- 应用启动时 sqlx 还会再跑一遍 ./migrations（语句都带 IF NOT EXISTS，重复执行无害）。
-- 注意：别忘了在环境变量里配好
--       DATABASE_URL=postgres://postgres:postgres@localhost:5432/drafftink_homework
-- ============================================================================

-- 用户表
CREATE TABLE IF NOT EXISTS users (
    id            SERIAL PRIMARY KEY,
    username      VARCHAR(50)  UNIQUE NOT NULL,
    password_hash TEXT         NOT NULL,
    display_name  VARCHAR(100) NOT NULL,
    created_at    TIMESTAMPTZ  NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- 班级表：归属于一位老师
CREATE TABLE IF NOT EXISTS classes (
    id         SERIAL PRIMARY KEY,
    teacher_id INTEGER      NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       VARCHAR(200) NOT NULL,
    semester   VARCHAR(50),
    created_at TIMESTAMPTZ  NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- 学生表
CREATE TABLE IF NOT EXISTS students (
    id             SERIAL PRIMARY KEY,
    class_id       INTEGER     NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    student_number VARCHAR(30) NOT NULL,
    name           VARCHAR(100) NOT NULL,
    UNIQUE (class_id, student_number)
);

-- 作业表
CREATE TABLE IF NOT EXISTS assignments (
    id         SERIAL PRIMARY KEY,
    class_id   INTEGER     NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    date       DATE        NOT NULL,
    subject    VARCHAR(50) NOT NULL DEFAULT '',
    title      VARCHAR(200) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- 提交记录表
CREATE TABLE IF NOT EXISTS submissions (
    id                SERIAL PRIMARY KEY,
    assignment_id     INTEGER NOT NULL REFERENCES assignments(id) ON DELETE CASCADE,
    student_id        INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    status            VARCHAR(20) NOT NULL DEFAULT '未交',
    score             TEXT,
    correction_status VARCHAR(20) NOT NULL DEFAULT '无需订正',
    wrong_questions   TEXT,
    hub_synced        BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (assignment_id, student_id)
);

-- 预警缓存表
CREATE TABLE IF NOT EXISTS local_warnings (
    id         SERIAL PRIMARY KEY,
    student_id INTEGER     NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    warning_id VARCHAR(50),
    reason     TEXT,
    severity   VARCHAR(20),
    status     VARCHAR(20) NOT NULL DEFAULT 'Open',
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);