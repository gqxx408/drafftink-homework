-- 错题分析模块：知识点树 + 错题记录 + 掌握度 + 复习队列。
-- sqlx::migrate! 按文件名顺序执行、并用 _sqlx_migrations 表跟踪只跑一次，故无需再写幂等判断。

-- 知识点：每科目一棵树，parent_id 支持层级（如「一元二次方程」→「判别式」）。
-- 父知识点不单独出题，其掌握度由子节点按出题次数加权聚合得出（见 mistake::mastery）。
CREATE TABLE IF NOT EXISTS knowledge_points (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    subject    TEXT NOT NULL,
    parent_id  INTEGER REFERENCES knowledge_points(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    UNIQUE (subject, parent_id, name)
);

-- 错题记录：一次错误 = 一行。
-- error_cause 取 concept|compute|read|careless 四值之一（blank 空白题不入错题库，走缺交预警）。
-- is_redo_passed：NULL=未重做；0=重做未过；1=重做通过。
-- question_hash 是题干归一化后的指纹，用于追踪「同题复发」——复发即复习调度失败的直接证据。
CREATE TABLE IF NOT EXISTS wrong_questions (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    student_id     INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    assignment_id  INTEGER NOT NULL REFERENCES assignments(id) ON DELETE CASCADE,
    kp_id          INTEGER NOT NULL REFERENCES knowledge_points(id) ON DELETE CASCADE,
    question_hash  TEXT,
    error_cause    TEXT NOT NULL,
    score_lost     REAL NOT NULL DEFAULT 0,
    is_redo_passed INTEGER,
    created_at     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_wrong_questions_student_kp
    ON wrong_questions (student_id, kp_id);
CREATE INDEX IF NOT EXISTS idx_wrong_questions_hash
    ON wrong_questions (question_hash);

-- 掌握度（BKT-lite）：一个（学生, 知识点）一行，是错题模块的核心表。
-- p_mastery 是贝叶斯掌握概率，初始先验 0.2，随每次练习由 mistake::mastery::update 更新。
CREATE TABLE IF NOT EXISTS kp_mastery (
    student_id      INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    kp_id           INTEGER NOT NULL REFERENCES knowledge_points(id) ON DELETE CASCADE,
    p_mastery       REAL NOT NULL DEFAULT 0.2,
    attempts        INTEGER NOT NULL DEFAULT 0,
    last_error_at   TEXT,
    last_correct_at TEXT,
    PRIMARY KEY (student_id, kp_id)
);

-- 复习队列（SM-2 简化版，粒度到「天」）：错题录入时自动入队，due_at = 录入日 + 1 天。
-- streak 连续通过次数，达到 2 次且 interval_days ≥ 14 即出队（不再出现在今日队列）。
CREATE TABLE IF NOT EXISTS review_schedule (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    student_id    INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    question_hash TEXT NOT NULL,
    kp_id         INTEGER NOT NULL REFERENCES knowledge_points(id) ON DELETE CASCADE,
    ease          REAL NOT NULL DEFAULT 2.5,
    interval_days INTEGER NOT NULL DEFAULT 1,
    due_at        TEXT NOT NULL,
    streak        INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_review_schedule_due
    ON review_schedule (due_at);
