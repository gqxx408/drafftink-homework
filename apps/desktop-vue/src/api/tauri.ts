// Tauri 命令薄封装：在 Tauri 运行时里走真实 invoke，否则回退到 mock。
//
// 命令名 = Rust 函数名（snake_case，如 `create_class`）——Tauri v2 的
// `rename_all = "camelCase"` 只作用于**参数名**，不改命令名，所以 invoke
// 第一参必须用 snake_case，参数键才用 camelCase。
import { invoke } from '@tauri-apps/api/core'
import { isTauri } from './env'
import * as mock from './mock'
import type {
  AssignmentDto,
  ClassDto,
  ClassHeatmapDto,
  KnowledgePointDto,
  KpMasteryView,
  RedoResult,
  ReviewItem,
  StudentDto,
  SubmissionDto,
  SubmissionDeltaDto,
  UserDto,
  WarningDto,
  WrongQuestionDto,
  XlsxImportReportDto,
  CorrectionRowDto,
  TeacherCommentDto,
  AnalyzerExamDto,
  AnalyzerStudentDto,
  AnalyzerCurveDto,
  AppUpdateInfo,
  HubApiUrlConfig,
} from '@/types'

// ── 鉴权 ──

export async function login(username: string, password: string): Promise<UserDto> {
  if (!isTauri) return mock.login(username, password)
  return invoke('login', { username, password })
}

export async function register(
  username: string,
  password: string,
  displayName: string,
): Promise<UserDto> {
  if (!isTauri) return mock.register(username, password, displayName)
  return invoke('register', { username, password, displayName })
}

export async function logout(): Promise<void> {
  if (!isTauri) {
    mock.logout()
    return
  }
  await invoke('logout')
}

/** 返回当前登录教师（未登录为 null）。供顶栏展示与路由守卫判断。 */
export async function currentUser(): Promise<UserDto | null> {
  if (!isTauri) return mock.currentUser()
  return invoke('current_user')
}

// ── 只读命令（teacher_id 由 Rust 会话态读取，前端零参数） ──

export async function listClasses(): Promise<ClassDto[]> {
  if (!isTauri) return mock.classes()
  return invoke('list_classes')
}

export async function listStudents(classId: number): Promise<StudentDto[]> {
  if (!isTauri) return mock.students(classId)
  return invoke('list_students', { classId })
}

export async function listAssignments(classId: number): Promise<AssignmentDto[]> {
  if (!isTauri) return mock.assignments(classId)
  return invoke('list_assignments', { classId })
}

export async function getSubmissions(classId: number): Promise<SubmissionDto[]> {
  if (!isTauri) return mock.submissions(classId)
  return invoke('get_submissions', { classId })
}

export async function getWarnings(
  classId: number,
  subject?: string,
): Promise<WarningDto[]> {
  if (!isTauri) return mock.warnings(classId, subject)
  return invoke('get_warnings', { classId, subject: subject ?? null })
}

/** 批量保存 dirty 改动（前端一切编辑经此落库，绝不直接碰 SQLite）。 */
export async function saveSubmissionsBulk(
  classId: number,
  deltas: SubmissionDeltaDto[],
): Promise<void> {
  if (!isTauri) {
    await mock.saveSubmissionsBulk(classId, deltas)
    return
  }
  await invoke('save_submissions_bulk', { classId, deltas })
}

// ── 写入命令（teacher_id 来自 Tauri 会话态，前端绝不传入） ──

/** 新建班级，返回新班级 id。 */
export async function createClass(name: string): Promise<number> {
  if (!isTauri) return mock.createClass(name)
  return invoke('create_class', { name })
}

/** 删除班级（级联删其学生/作业/提交）。 */
export async function deleteClass(classId: number): Promise<void> {
  if (!isTauri) {
    mock.deleteClass(classId)
    return
  }
  await invoke('delete_class', { classId })
}

/** 新建一次作业，返回新作业 id。`subject` 可选（空/不传 = 未填，落库空串）。 */
export async function createAssignment(
  classId: number,
  date: string,
  content: string,
  examType: string,
  subject?: string,
): Promise<number> {
  if (!isTauri)
    return mock.createAssignment(classId, date, subject ?? '', content, examType)
  return invoke('create_assignment', {
    classId,
    date,
    content,
    examType,
    subject: subject ?? null,
  })
}

/**
 * 导入学生名单：**弹原生「打开文件」对话框让老师选 xlsx**，Rust 侧读盘解析。
 *
 * 与导出同构（2026-10-02 统一改造）：导入 / 导出 Excel / 导出 PDF 三条路径
 * 走同一套原生对话框语义，取消 = 返回 `null`。
 *
 * @returns 导入报告（added/updated/failed）；老师点「取消」时返回 `null`（未动数据库）。
 */
export async function importStudentsFile(classId: number): Promise<XlsxImportReportDto | null> {
  // 浏览器预览没有原生对话框：与其假装成功，不如直说——
  // null 的语义是"用户取消"，抛出才是"这事在浏览器里做不了"。
  if (!isTauri) throw new Error('浏览器预览模式不支持导入名单，请在桌面端使用')
  return invoke('import_students_file', { classId })
}

// ── 学期评语 / 教师寄语（crates/homework-core/src/commands/facade.rs） ──

/**
 * 读一名学生的学期评语；没写过返回 `null`（面板据此显示占位文案）。
 *
 * 学期名由 Rust 侧按班级推导，与总评 PDF 用同一个 `resolve_semester`，
 * 所以前端既不用传 semester，也不该自己拼——拼错就出现「评语存 A 学期、报告画 B 学期」。
 */
export async function getTeacherComment(
  classId: number,
  studentId: number,
): Promise<TeacherCommentDto | null> {
  if (!isTauri) return null
  return invoke('get_teacher_comment', { classId, studentId })
}

/**
 * 写（或清空）一名学生的学期评语。
 *
 * `text` 传空串 = 清空（Rust 侧直接删行，不留空壳）。这不是"防呆"：
 * 老师改主意了想撤掉一段话，比留个空框在 PDF 里更常见。
 */
export async function saveTeacherComment(
  classId: number,
  studentId: number,
  text: string,
): Promise<void> {
  if (!isTauri) return
  await invoke('save_teacher_comment', { classId, studentId, text })
}

// ── 错题分析（crates/homework-core/src/mistake） ──

/** 录一条错题：同时写错题表 + BKT 掌握度 + SM-2 复习队列（Rust 侧一个事务）。 */
export async function addWrongQuestion(
  studentId: number,
  assignmentId: number,
  kpId: number,
  errorCause: string,
  scoreLost: number,
  questionHash?: string | null,
): Promise<WrongQuestionDto> {
  if (!isTauri)
    return mock.addWrongQuestion(studentId, assignmentId, kpId, errorCause, scoreLost, questionHash)
  return invoke('add_wrong_question', {
    studentId,
    assignmentId,
    kpId,
    errorCause,
    scoreLost,
    questionHash: questionHash ?? null,
  })
}

/** 某生某科目的知识点掌握度（含沿树聚合的父级），学生画像页用。 */
export async function getStudentMastery(
  studentId: number,
  subject: string,
): Promise<KpMasteryView[]> {
  if (!isTauri) return mock.studentMastery(studentId, subject)
  return invoke('get_student_mastery', { studentId, subject })
}

/** 某班某日（默认今天）的复习队列，按学号排序。 */
export async function getReviewQueue(classId: number, day?: string | null): Promise<ReviewItem[]> {
  if (!isTauri) return mock.reviewQueue(classId, day)
  return invoke('get_review_queue', { classId, day: day ?? null })
}

/** 重做一条复习题：通过 → 间隔放大，未过 → 归零；返回结果供就地刷新。 */
export async function recordRedo(reviewId: number, passed: boolean): Promise<RedoResult> {
  if (!isTauri) return mock.recordRedo(reviewId, passed)
  return invoke('record_redo', { reviewId, passed })
}

// ── 知识点管理 ──

/** 某科目全部知识点（父在前），管理页与补标下拉共用。 */
export async function listKnowledgePoints(subject: string): Promise<KnowledgePointDto[]> {
  if (!isTauri) return mock.knowledgePoints(subject)
  return invoke('list_knowledge_points', { subject })
}

/** 新建知识点（可挂父级，父子必须同科目），返回新 id。 */
export async function createKnowledgePoint(
  subject: string,
  parentId: number | null,
  name: string,
): Promise<number> {
  if (!isTauri) return mock.createKnowledgePoint(subject, parentId, name)
  return invoke('create_knowledge_point', { subject, parentId, name })
}

/** 删除知识点（有练习记录或子节点时后端拒绝），返回被删 id。 */
export async function deleteKnowledgePoint(kpId: number): Promise<number> {
  if (!isTauri) return mock.deleteKnowledgePoint(kpId)
  return invoke('delete_knowledge_point', { kpId })
}

/** 班级热力图：行=学生、列=知识点，格子=掌握度+错因分布+系统性薄弱（doc 3.4）。 */
export async function getClassHeatmap(classId: number, subject: string): Promise<ClassHeatmapDto> {
  if (!isTauri) return mock.classHeatmap(classId, subject)
  return invoke('get_class_heatmap', { classId, subject })
}

/**
 * 导出某班成绩为可编辑 xlsx，**弹原生「另存为」对话框让用户选位置**。
 *
 * 与 `importStudentsFile` / `exportSemesterPdf` 同构：取消 = `null`（未落盘）。
 *
 * @returns 保存路径；用户在对话框里点「取消」时返回 `null`。
 */
export async function exportGradesXlsx(classId: number): Promise<string | null> {
  if (!isTauri) throw new Error('浏览器预览模式不支持导出，请在桌面端使用')
  return invoke('export_grades_xlsx', { classId })
}

/**
 * 导出某班成绩为 ODS（ODF 1.2 / ISO/IEC 26300）——十年归档推荐格式。
 *
 * 与 `exportGradesXlsx` 共用后端同一份成绩矩阵，单元格逐格一致；
 * ODS 额外带一个「导出说明」sheet 与归档元信息，数值成绩可直接求和。
 * 同样弹原生「另存为」，取消 = `null`（未落盘）。
 *
 * @returns 保存路径；用户在对话框里点「取消」时返回 `null`。
 */
export async function exportGradesOds(classId: number): Promise<string | null> {
  if (!isTauri) throw new Error('浏览器预览模式不支持导出，请在桌面端使用')
  return invoke('export_grades_ods', { classId })
}

/**
 * 导出某班学期总评 PDF（整班一份多页，每生一页），**弹原生「另存为」对话框让用户选位置**。
 *
 * 报告含：六维加权综合得分 +「超过了班内 xx% 的同学」百分位、期中/期末考试分数、
 * 逐维度个人与班均对照、订正与错题统计、教师寄语与家长签字栏。
 *
 * @returns 保存路径；用户在对话框里点「取消」时返回 `null`（此时未写任何文件）。
 */
export async function exportSemesterPdf(classId: number): Promise<string | null> {
  // 浏览器预览模式没有原生对话框，直接抛错而不是返回 null——
  // null 的语义是"用户在对话框里点了取消"，两者混淆会显示错误提示。
  if (!isTauri) throw new Error('浏览器预览模式不支持导出，请在桌面端使用')
  return invoke('export_semester_pdf', { classId })
}

/** 在资源管理器中打开所在目录并选中该文件（用于"已导出：xxx.pdf"的可点击提示）。 */
export async function revealPath(path: string): Promise<boolean> {
  if (!isTauri) return false
  return invoke('reveal_path', { path })
}

/** 订正追踪：某班每次作业的订正进度（按作业日期倒序）。 */
export async function getCorrectionSummary(
  classId: number,
): Promise<CorrectionRowDto[]> {
  if (!isTauri) return mock.correctionSummary(classId)
  return invoke('get_correction_summary', { classId })
}

/**
 * 本地成绩分析仪（G9）：弹原生对话框选阅卷系统导出的成绩表 → 本地分析 →
 * 原生「另存为」写**单文件 HTML 报告**（自包含、零外链、默认不含全班排名）。
 *
 * 取消 = `null`；浏览器预览模式不支持（与导入/导出同一套原生对话框语义）。
 * 首次使用会自动写出列映射草稿（`.grade.json`），答案需教师在文件里补填。
 */
export async function analyzeGradesToHtml(): Promise<string | null> {
  if (!isTauri) throw new Error('浏览器预览模式不支持成绩分析，请在桌面端使用')
  return invoke('analyze_grades_to_html')
}

/** 分析库里已存考次（日期倒序）。 */
export async function analyzerListExams(): Promise<AnalyzerExamDto[]> {
  if (!isTauri) throw new Error('浏览器预览模式不支持成绩分析，请在桌面端使用')
  return invoke('analyzer_list_exams')
}

/** 分析库里出现过的学生（选人下拉）。 */
export async function analyzerListStudents(): Promise<AnalyzerStudentDto[]> {
  if (!isTauri) throw new Error('浏览器预览模式不支持成绩分析，请在桌面端使用')
  return invoke('analyzer_list_students')
}

/** 某学生的跨考次成长数据 + T 分数曲线 SVG（后端生成，前端 v-html 渲染）。 */
export async function analyzerGrowthCurve(code: string): Promise<AnalyzerCurveDto> {
  if (!isTauri) throw new Error('浏览器预览模式不支持成绩分析，请在桌面端使用')
  return invoke('analyzer_growth_curve', { code })
}

/** 确认一条本机预警（Open → Acknowledged）。返回是否真的翻了状态。 */
export async function ackWarning(warningId: string): Promise<boolean> {
  if (!isTauri) return true
  return invoke('ack_warning', { warningId })
}

/**
 * 启动时检查 Gitee release 是否有更新（匿名查询，无需 token）。
 * 本地开发构建返回 null（未注入 BUILD_TIME），前端据此不显示任何提示。
 */
export async function checkAppUpdate(): Promise<AppUpdateInfo | null> {
  if (!isTauri) return null
  return invoke('check_app_update')
}

/** 下载更新安装包到用户下载目录；返回落盘路径，不自动安装。 */
export async function downloadAppUpdate(
  assetName: string,
  url: string,
): Promise<string> {
  if (!isTauri) throw new Error('浏览器预览模式不支持下载更新')
  return invoke('download_app_update', { assetName, url })
}

/** 读取当前生效的服务器地址（环境变量或配置文件）。 */
export async function getHubApiUrl(): Promise<HubApiUrlConfig> {
  if (!isTauri) return { url: '', source: 'none' }
  return invoke('get_hub_api_url')
}

/** 保存服务器地址；空串 = 清空回到单机模式。重启 App 后生效。 */
export async function setHubApiUrl(url: string): Promise<void> {
  if (!isTauri) throw new Error('浏览器预览模式不支持保存服务器配置')
  return invoke('set_hub_api_url', { url })
}

// ── P2/P3 跨产品集成（需 C/S 模式）────────────────────────────

export function itembankListItems(): Promise<unknown[]> {
  if (!isTauri) throw new Error('题库导入需要桌面端 C/S 模式')
  return invoke('itembank_list_items')
}

export function importExamgenRef(req: {
  paperId: string
  commit: string
  sid: string
  capability: string
}): Promise<unknown> {
  if (!isTauri) throw new Error('题库导入需要桌面端 C/S 模式')
  return invoke('import_examgen_ref', req)
}

export function exchangeBuildPackage(req: Record<string, unknown>): Promise<unknown> {
  if (!isTauri) throw new Error('交换包出包需要桌面端 C/S 模式')
  return invoke('exchange_build_package', { req })
}

export function exchangeIngestResults(result: unknown): Promise<unknown> {
  if (!isTauri) throw new Error('结果回传需要桌面端 C/S 模式')
  return invoke('exchange_ingest_results', { result })
}

export function exchangeDispatch(
  pkg: unknown,
  quickmarkUrl: string,
  quickmarkToken: string,
): Promise<unknown> {
  if (!isTauri) throw new Error('交换包投递需要桌面端')
  return invoke('exchange_dispatch', { pkg, quickmarkUrl, quickmarkToken })
}
