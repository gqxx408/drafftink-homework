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
  /** 学科（assignments.subject 列，界面展示用）；空串 = 未填，界面回落到类型标签。 */
  subject: string
  /** 落库字符串：regular / homework / quiz / mock / midterm / final / competition */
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
  /** 树深（根 = 0）：章 → 节 → 考点 任意层级，画像页照此缩进 */
  depth: number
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

/** 知识点（`parentId = null` 表示章节根；每科目一棵树，深度不限）。
 *  `depth` 是后端 DFS 序下的树深（根 = 0），前端照此缩进即可，不用自己组树。 */
export interface KnowledgePointDto {
  id: number
  subject: string
  parentId: number | null
  name: string
  depth: number
}

/** 四错因计数（热力图 tooltip 错因占比条的数据源）。 */
export interface CauseCountsDto {
  concept: number
  compute: number
  read: number
  careless: number
}

/** 热力图一格 = 一个（学生, 知识点）交点；`pMastery: null` = 没练过（渲染空格，不是 0）。 */
export interface HeatmapCellDto {
  pMastery: number | null
  attempts: number
  causes: CauseCountsDto | null
  isSystemic: boolean
}

/** 热力图一行 = 一个学生；`cells` 与 `kpIds` 下标对齐。 */
export interface HeatmapRowDto {
  studentId: number
  name: string
  studentNumber: string
  cells: HeatmapCellDto[]
}

/** 班级热力图（doc 3.4 教学盲区检测）；列只铺「本班有掌握度记录」的知识点。 */
export interface ClassHeatmapDto {
  subject: string
  kpIds: number[]
  kpNames: string[]
  rows: HeatmapRowDto[]
}

/** 订正追踪一行：某次作业的订正进度。 */
export interface CorrectionRowDto {
  assignmentId: number
  date: string
  title: string
  total: number
  pending: number
  done: number
  reCorrect: number
}

/** 分析库里已存考次（成绩分析·跨考次追踪）。 */
export interface AnalyzerExamDto {
  id: number
  name: string
  date: string
  n: number
}

export interface AnalyzerStudentDto {
  code: string
  name: string
}

export interface GrowthPointDto {
  examName: string
  date: string
  total: number
  tScore: number | null
  percentile: number | null
}

export interface AnalyzerCurveDto {
  points: GrowthPointDto[]
  svg: string
}

/** 常用科目（管理页下拉；与错题页默认科目「数学」保持一致）。 */
export const SUBJECTS: string[] = ['数学', '语文', '英语', '物理', '化学', '生物', '历史', '地理']

/** 学科 → 标签配色类（对应 styles.css 的 .subject-*）；未知学科回落中性底色。 */
export function subjectTagClass(subject: string): string {
  const map: Record<string, string> = {
    数学: 'subject-math',
    语文: 'subject-chinese',
    英语: 'subject-english',
    物理: 'subject-physics',
    化学: 'subject-chemistry',
    生物: 'subject-biology',
    历史: 'subject-history',
    地理: 'subject-geography',
  }
  return map[subject] ?? ''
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

/**
 * 作业类型选项；`value` 与 Rust `ExamType::as_str()` 落库字符串严格对应，
 * `label` 与 `ExamType::label()` 保持一致。**顺序必须跟 Rust `ExamType::ALL` 对齐**——
 * 下拉框从这份数组渲染，落错的顺序会让老师在作业列表里认错列。
 *
 * 注意：`EXAM_TYPES[1]` 被成绩页当作「回家作业」的默认值，新增选项请插在
 * 索引 ≥2 的位置，别把默认选项顶掉。
 */
export const EXAM_TYPES: { value: string; label: string }[] = [
  { value: 'regular', label: '常规' },
  { value: 'homework', label: '回家作业' },
  { value: 'quiz', label: '随堂测' },
  { value: 'mock', label: '月考/模拟' },
  { value: 'midterm', label: '期中考试' },
  { value: 'final', label: '期末考' },
  { value: 'competition', label: '竞赛' },
]

// ── 学期评语 / 教师寄语（与 Rust `TeacherCommentDto` 对应）──

/**
 * 一名学生某学期的教师寄语。
 *
 * 这是总评报告里唯一「由人写」的一段（其余都是算出来的数字），
 * 录入粒度是**按学生单独写**（点某个学生改这一段话），不做整班批量面板。
 */
export interface TeacherCommentDto {
  studentId: number
  /** 该评语归属的学期名，与总评 PDF 同一口径（Rust 侧按班级推导后回传，前端不拼）。 */
  semester: string
  text: string
  /** 最后修改时间（"YYYY-MM-DD HH:MM:SS"）。 */
  updatedAt: string
}

// ── P2P 同事同步（与 Rust `P2pStatusDto` / `PeerDto` 对应）──

/** P2P 状态：off=未启动（未登录或 HW_P2P=0）/ starting=装配中 / on=就绪 / error=降级单机 / server=C/S 模式由服务端共享，P2P 停用。 */
export type P2pState = 'off' | 'starting' | 'on' | 'error' | 'server'

/** 一位已信任同事（peers.json 的一行）。 */
export interface PeerDto {
  nodeId: string
  displayName: string
  lastSeen: string
  lastAddr: string
  classKeys: string[]
}

/** 状态栏数据源：节点身份、连上的同事、待确认名单、上次文件同步。 */
export interface P2pStatusDto {
  state: P2pState
  peerId: string
  displayName: string
  /** 事件里带的学科（P2P 侧字符串，语文/数学/Chinese 都可能出现）。 */
  subject: string
  startedAt: string
  /** 本机 libp2p 监听地址（同事拨号用这个）。 */
  listenAddrs: string[]
  /** 同步通道是否可用（null = 后台还没上报）。 */
  connection: boolean | null
  connected: number
  peerNames: string[]
  /** 待确认（TOFU）同事：昵称 + PeerId 前 8 位。 */
  pending: string[]
  trusted: PeerDto[]
  /** 通道 B 共享目录（null = 未开启）。 */
  syncFolder: string | null
  /** [时刻, 收, 发]；null = 还没同步过。 */
  lastFileSync: [string, number, number] | null
  lastError: string | null
  /** 装配失败原因（仅 state=error）。 */
  bootError: string | null
}

/** 启动更新检测：Gitee release 信息（Rust updater::UpdateInfo 的镜像）。 */
export interface AppUpdateInfo {
  tag: string
  publishedAt: string
  body: string
  /** 按当前平台挑好的安装包文件名；空串表示 release 里没有合适安装包。 */
  assetName: string
  assetUrl: string
  /** Gitee release 页面：附件未补挂时引导老师去这里手动下载。 */
  releaseUrl: string
}

/** 当前生效的服务器地址及其来源。 */
export interface HubApiUrlConfig {
  url: string
  /** environment（系统环境变量，优先级高）/ config（配置文件）/ none（单机模式）。 */
  source: 'environment' | 'config' | 'none'
}
