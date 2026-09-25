-- 作业类型：给每次作业打上考试类型标签，同步成绩到中枢时一并带上，
-- 中枢据此按考试难度归一化成绩做预警判定。
-- 已有的作业统一按“常规作业(regular)”处理，不丢历史。
-- 说明：sqlx::migrate! 会用 _sqlx_migrations 表跟踪本迁移只跑一次，无需再写幂等判断。
ALTER TABLE assignments ADD COLUMN exam_type VARCHAR(20) NOT NULL DEFAULT 'regular';