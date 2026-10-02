// 浏览器 dev 模式下的样例数据 + 增删改：形状与 Tauri 命令返回的 DTO 完全一致，
// 让只读/写入网格在没有后端、没有真实 hw.db 时也能完整预览交互。
//
// 与 Tauri 端一样：teacher_id 由“会话态”托管（这里即 `currentUser`），
// 写入函数不接收 teacherId，写入前若未登录由 LoginView 拦截。
import type {
  AssignmentDto,
  ClassDto,
  FailedRowDto,
  KpMasteryView,
  RedoResult,
  ReviewItem,
  StudentDto,
  SubmissionDto,
  UserDto,
  WarningDto,
  WrongQuestionDto,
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

// ── 错题分析（浏览器预览用样例，形状与 Rust 返回一致） ──

let reviewSeq = 500
/** mock 复习队列：重做后真实出队/推进，页面交互可完整预览。 */
const reviewStore: ReviewItem[] = [
  {
    reviewId: 501,
    studentId: 1,
    studentName: '张三',
    kpId: 11,
    kpName: '一元二次方程·判别式',
    errorCause: 'concept',
    questionHash: 'q-demo-1',
    dueAt: '2026-10-01',
    intervalDays: 1,
    streak: 0,
  },
  {
    reviewId: 502,
    studentId: 2,
    studentName: '李四',
    kpId: 11,
    kpName: '一元二次方程·判别式',
    errorCause: 'compute',
    questionHash: 'q-demo-2',
    dueAt: '2026-09-28',
    intervalDays: 3,
    streak: 1,
  },
  {
    reviewId: 503,
    studentId: 3,
    studentName: '王五',
    kpId: 12,
    kpName: '二次函数·图像平移',
    errorCause: 'read',
    questionHash: 'q-demo-3',
    dueAt: '2026-10-01',
    intervalDays: 1,
    streak: 0,
  },
]

export function reviewQueue(classId: number, day?: string | null): ReviewItem[] {
  const due = day || new Date().toISOString().slice(0, 10)
  const inClass = new Set(students(classId).map((s) => s.id))
  return reviewStore
    .filter((r) => inClass.has(r.studentId) && r.dueAt <= due)
    .sort((a, b) => a.dueAt.localeCompare(b.dueAt))
}

export function recordRedo(reviewId: number, passed: boolean): RedoResult {
  const idx = reviewStore.findIndex((r) => r.reviewId === reviewId)
  if (idx < 0) throw new Error(`复习项不存在：${reviewId}`)
  const r = reviewStore[idx]
  if (passed) {
    r.intervalDays = Math.max(1, Math.round(r.intervalDays * 2.5))
    r.streak += 1
  } else {
    r.intervalDays = 1
    r.streak = 0
  }
  r.dueAt = new Date(Date.now() + r.intervalDays * 86400000).toISOString().slice(0, 10)
  const graduated = r.streak >= 2 && r.intervalDays >= 14
  const pMastery = passed ? 0.62 : 0.31
  if (graduated) reviewStore.splice(idx, 1)
  return {
    reviewId,
    passed,
    pMastery,
    level: pMastery >= 0.85 ? '已掌握' : pMastery >= 0.6 ? '不稳定' : '未掌握',
    intervalDays: r.intervalDays,
    ease: 2.5,
    dueAt: r.dueAt,
    graduated,
  }
}

export function studentMastery(studentId: number, subject: string): KpMasteryView[] {
  const base = studentId === 3 ? 0.72 : 0.44
  const leaves: KpMasteryView[] = [
    {
      kpId: 11,
      kpName: '判别式',
      parentId: 10,
      pMastery: base,
      attempts: 4,
      level: base >= 0.85 ? '已掌握' : base >= 0.6 ? '不稳定' : '未掌握',
      isSystemic: base < 0.5,
    },
    {
      kpId: 12,
      kpName: '配方法',
      parentId: 10,
      pMastery: Math.min(1, base + 0.18),
      attempts: 2,
      level: base + 0.18 >= 0.85 ? '已掌握' : base + 0.18 >= 0.6 ? '不稳定' : '未掌握',
      isSystemic: false,
    },
  ]
  const wsum = leaves.reduce((s, l) => s + Math.max(1, l.attempts), 0)
  const agg = leaves.reduce((s, l) => s + l.pMastery * Math.max(1, l.attempts), 0) / wsum
  return [
    {
      kpId: 10,
      kpName: subject === '数学' ? '一元二次方程' : `${subject}·章节`,
      parentId: null,
      pMastery: agg,
      attempts: leaves.reduce((s, l) => s + l.attempts, 0),
      level: agg >= 0.85 ? '已掌握' : agg >= 0.6 ? '不稳定' : '未掌握',
      isSystemic: false,
    },
    ...leaves,
  ]
}

export function addWrongQuestion(
  studentId: number,
  assignmentId: number,
  kpId: number,
  errorCause: string,
  scoreLost: number,
  questionHash?: string | null,
): WrongQuestionDto {
  const stu = students(1).find((s) => s.id === studentId)
  reviewStore.push({
    reviewId: ++reviewSeq,
    studentId,
    studentName: stu?.name ?? `学生${studentId}`,
    kpId,
    kpName: kpId === 11 ? '一元二次方程·判别式' : '知识点',
    errorCause,
    questionHash: questionHash ?? `q-mock-${reviewSeq}`,
    dueAt: new Date(Date.now() + 86400000).toISOString().slice(0, 10),
    intervalDays: 1,
    streak: 0,
  })
  return {
    id: reviewSeq,
    studentId,
    assignmentId,
    kpId,
    questionHash: questionHash ?? '',
    errorCause,
    scoreLost,
  }
}
