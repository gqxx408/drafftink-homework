// 与 apps/desktop-tauri/src/main.rs 中 DTO 字段一一对应的展示层类型。
// 字段命名用 camelCase（Tauri 命令已 rename_all = "camelCase"）。

export interface ClassDto {
  id: number
  name: string
}

export interface StudentDto {
  id: number
  classId: number
  name: string
  studentNumber: string
}

export interface AssignmentDto {
  id: number
  date: string
  title: string
  /** 落库字符串：regular / homework / quiz / mock / final / competition */
  examType: string
}

export interface SubmissionDto {
  assignmentId: number
  studentId: number
  status: string
  score: string | null
  correctionStatus: string
  wrongQuestions: string | null
  gradeLevel: string | null
}

export interface WarningDto {
  studentId: number
  warningId: string
  reason: string
  severity: string
  status: string
  createdAt: string
}

// ── Phase 2 编辑交互相关类型 ──

/** 单元格四个可编辑字段（顺序即键盘 Tab/Alt+数字 的循环顺序）。 */
export type CellField = 'status' | 'score' | 'grade' | 'correction'

/** 提交状态下拉选项。 */
export const STATUS_VALUES: string[] = ['已交', '未交', '补交', '免做']
/** 等第下拉选项（禁止自由输入）。 */
export const GRADE_VALUES: string[] = ['优', '良', '及格', '待及格']
/** 订正状态下拉选项（含 spec 新增的「二次订正」）。 */
export const CORRECTION_VALUES: string[] = ['无需订正', '待订正', '已订正', '二次订正']

/** 单笔单元格改动（Tauri 命令 `saveSubmissionsBulk` 的原子单元）。 */
export interface SubmissionDeltaDto {
  studentId: number
  assignmentId: number
  /** `status` / `score` / `grade` / `correction` */
  field: CellField
  /** `null` 表示清空该字段（成绩/等第置空） */
  value: string | null
}

// ── 错题分析模块（后端：crates/homework-core/src/mistake） ──

/** 错因四值枚举：概念不懂 / 计算失误 / 审题偏差 / 粗心。空白题（blank）刻意不入枚举。 */
export type ErrorCause = 'concept' | 'compute' | 'read' | 'careless'

/** 错因四 pill：教师一眼点得出，`short` 是批改流里的最小点击目标。 */
export const CAUSE_OPTIONS: { value: ErrorCause; short: string; label: string }[] = [
  { value: 'concept', short: '概', label: '概念不懂' },
  { value: 'compute', short: '算', label: '计算失误' },
  { value: 'read', short: '审', label: '审题偏差' },
  { value: 'careless', short: '粗', label: '粗心' },
]

/** 错因 → CSS 变量（组件里只写 var()，不硬编码色值）。 */
export const CAUSE_COLOR: Record<ErrorCause, string> = {
  concept: 'var(--cause-concept)',
  compute: 'var(--cause-compute)',
  read: 'var(--cause-read)',
  careless: 'var(--cause-careless)',
}

/** 落库错因串（与 Rust `ErrorCause::as_str` 一致），非法值一律回落 careless。 */
export function toErrorCause(v: string | null | undefined): ErrorCause {
  const hit = CAUSE_OPTIONS.find((c) => c.value === v)
  return hit ? hit.value : 'careless'
}

/** 学生 × 知识点掌握度视图（含沿知识点树加权聚合后的父级）。 */
export interface KpMasteryView {
  kpId: number
  kpName: string
  parentId: number | null
  /** 掌握概率 0–1 */
  pMastery: number
  /** 该知识点出题次数（父节点 = 子节点加权） */
  attempts: number
  level: string // 已掌握 / 不稳定 / 未掌握
  /** concept 错 ≥3 次且掌握度 <0.5 → 系统性薄弱，需要重讲而不是重做 */
  isSystemic: boolean
}

/** 复习队列一条（SM-2 调度的待重做错题）。 */
export interface ReviewItem {
  reviewId: number
  studentId: number
  studentName: string
  kpId: number
  kpName: string
  errorCause: string
  questionHash: string
  dueAt: string
  intervalDays: number
  streak: number
}

/** 本次重做的结果（Rust `RedoResult`）：只刷新被点掉的那一条，不整页重来。 */
export interface RedoResult {
  reviewId: number
  passed: boolean
  pMastery: number
  level: string
  intervalDays: number
  ease: number
  dueAt: string
  graduated: boolean
}

/** 录入的错题（Rust `WrongQuestion`）+ 前端不关心的派生字段留空。 */
export interface WrongQuestionDto {
  id: number
  studentId: number
  assignmentId: number
  kpId: number
  questionHash: string
  errorCause: string
  scoreLost: number
}

// ── 阶段 1.5：登录 + 写入命令相关类型 ──

/** 登录成功后返回的教师账号（不含 `passwordHash`）。 */
export interface UserDto {
  id: number
  username: string
  displayName: string
}

/** 单条导入失败行（学号 + 姓名），供前端提示。 */
export interface FailedRowDto {
  studentNumber: string
  name: string
}

/** xlsx 学生名单导入结果报告（与 Rust `XlsxImportReportDto` 对应）。 */
export interface XlsxImportReportDto {
  added: number
  updated: number
  failed: number
  failedRows: FailedRowDto[]
}

/** 作业类型六选项；`value` 与 Rust `ExamType::as_str` 落库字符串严格对应。 */
export const EXAM_TYPES: { value: string; label: string }[] = [
  { value: 'regular', label: '常规' },
  { value: 'homework', label: '回家作业' },
  { value: 'quiz', label: '随堂测' },
  { value: 'mock', label: '月考/模拟' },
  { value: 'final', label: '期中/期末' },
  { value: 'competition', label: '竞赛' },
]
