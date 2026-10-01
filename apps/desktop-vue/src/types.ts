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
