// 浏览器 dev 模式下的样例数据 + 增删改：形状与 Tauri 命令返回的 DTO 完全一致，
// 让只读/写入网格在没有后端、没有真实 hw.db 时也能完整预览交互。
//
// 与 Tauri 端一样：teacher_id 由“会话态”托管（这里即 `currentUser`），
// 写入函数不接收 teacherId，写入前若未登录由 LoginView 拦截。
import type {
  AssignmentDto,
  ClassDto,
  FailedRowDto,
  StudentDto,
  SubmissionDto,
  UserDto,
  WarningDto,
  XlsxImportReportDto,
} from '@/types'

// ── 会话态（模拟 Tauri 登录态） ──
let sessionUser: UserDto | null = null
let nextId = 100

// ── 内存可变数据 ──
let classesArr: ClassDto[] = [
  { id: 1, name: '高一(3)班' },
  { id: 2, name: '高二(1)班' },
]

const studentsMap: Record<number, StudentDto[]> = {
  1: [
    { id: 1, classId: 1, name: '张三', studentNumber: '2023001' },
    { id: 2, classId: 1, name: '李四', studentNumber: '2023002' },
    { id: 3, classId: 1, name: '王五', studentNumber: '2023003' },
  ],
  2: [
    { id: 4, classId: 2, name: '赵六', studentNumber: '2023004' },
    { id: 5, classId: 2, name: '钱七', studentNumber: '2023005' },
  ],
}

const assignmentsMap: Record<number, AssignmentDto[]> = {
  1: [
    { id: 1, date: '2026-09-01', title: '第一次作业', examType: 'homework' },
    { id: 2, date: '2026-09-08', title: '随堂测 1', examType: 'quiz' },
    { id: 3, date: '2026-09-15', title: '月考', examType: 'mock' },
  ],
  2: [{ id: 4, date: '2026-09-02', title: '第一次作业', examType: 'homework' }],
}

// ── 鉴权 ──

export function login(username: string, _password: string): UserDto {
  sessionUser = { id: 1, username, displayName: username }
  return sessionUser
}

export function register(
  username: string,
  _password: string,
  displayName: string,
): UserDto {
  sessionUser = { id: 1, username, displayName }
  return sessionUser
}

export function logout(): void {
  sessionUser = null
}

export function currentUser(): UserDto | null {
  return sessionUser
}

// ── 只读 ──

export function classes(): ClassDto[] {
  return classesArr
}

export function students(classId: number): StudentDto[] {
  return studentsMap[classId] ?? []
}

export function assignments(classId: number): AssignmentDto[] {
  return assignmentsMap[classId] ?? []
}

/** 给该班每个学生 × 每次作业一个 baseline（默认「未交」），便于预览编辑。 */
export function submissions(classId: number): SubmissionDto[] {
  const stus = studentsMap[classId] ?? []
  const asgs = assignmentsMap[classId] ?? []
  const out: SubmissionDto[] = []
  stus.forEach((s, i) => {
    asgs.forEach((a, j) => {
      out.push({
        assignmentId: a.id,
        studentId: s.id,
        status: i === 0 && j === 0 ? '已交' : '未交',
        score: null,
        correctionStatus: '无需订正',
        wrongQuestions: null,
        gradeLevel: null,
      })
    })
  })
  return out
}

export function warnings(_classId: number): WarningDto[] {
  // 演示用：仅给前两个学生挂两条预警
  return [
    { studentId: 3, warningId: 'w-1001', reason: '缺交 1 次（第一次作业）', severity: 'Medium', status: 'Open', createdAt: '2026-09-02T08:00:00Z' },
    { studentId: 2, warningId: 'w-1002', reason: '连续下降 + 订正逾期', severity: 'High', status: 'Open', createdAt: '2026-09-16T08:00:00Z' },
  ]
}

/** 浏览器预览下的批量保存：不落库，仅模拟成功返回（页面 dirty 由前端本地清空）。 */
export async function saveSubmissionsBulk(
  _classId: number,
  _deltas: import('@/types').SubmissionDeltaDto[],
): Promise<void> {
  return
}

// ── 写入 ──

export function createClass(name: string): number {
  const id = nextId++
  classesArr = [...classesArr, { id, name }]
  return id
}

export function deleteClass(classId: number): void {
  classesArr = classesArr.filter((c) => c.id !== classId)
  delete studentsMap[classId]
  delete assignmentsMap[classId]
}

export function createAssignment(
  classId: number,
  date: string,
  content: string,
  examType: string,
): number {
  const arr = assignmentsMap[classId] ?? (assignmentsMap[classId] = [])
  const id = nextId++
  arr.push({ id, date, title: content, examType })
  assignmentsMap[classId] = [...arr] // 新引用触发刷新
  return id
}

/**
 * 导入名单：浏览器预览不解析真实 xlsx，仅模拟新增 2 名学生并返回报告；
 * 真实解析在 Tauri 端（前端读 xlsx → base64 传入）。
 */
export async function importStudents(
  classId: number,
  _xlsxBase64: string,
): Promise<XlsxImportReportDto> {
  const arr = studentsMap[classId] ?? (studentsMap[classId] = [])
  const added: StudentDto[] = []
  for (let i = 1; i <= 2; i++) {
    const num = `M${classId}${String(arr.length + i).padStart(3, '0')}`
    added.push({ id: nextId++, classId, name: `导入${i}`, studentNumber: num })
  }
  studentsMap[classId] = [...arr, ...added]
  const failedRows: FailedRowDto[] = []
  return { added: added.length, updated: 0, failed: 0, failedRows }
}
