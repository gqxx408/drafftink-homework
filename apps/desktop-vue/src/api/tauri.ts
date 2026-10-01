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
  StudentDto,
  SubmissionDto,
  SubmissionDeltaDto,
  UserDto,
  WarningDto,
  XlsxImportReportDto,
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

export async function getWarnings(classId: number): Promise<WarningDto[]> {
  if (!isTauri) return mock.warnings(classId)
  return invoke('get_warnings', { classId })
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

/** 新建一次作业，返回新作业 id。 */
export async function createAssignment(
  classId: number,
  date: string,
  content: string,
  examType: string,
): Promise<number> {
  if (!isTauri) return mock.createAssignment(classId, date, content, examType)
  return invoke('create_assignment', { classId, date, content, examType })
}

/**
 * 导入学生名单：前端读 xlsx → base64 字符串传入，Tauri 端解码并解析。
 * 返回导入报告（added/updated/failed）。
 */
export async function importStudents(
  classId: number,
  xlsxBase64: string,
): Promise<XlsxImportReportDto> {
  if (!isTauri) return mock.importStudents(classId, xlsxBase64)
  return invoke('import_students', { classId, xlsxBase64 })
}
