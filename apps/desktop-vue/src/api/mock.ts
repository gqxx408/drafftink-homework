// 浏览器 dev 模式下的样例数据 + 增删改：形状与 Tauri 命令返回的 DTO 完全一致，
// 让只读/写入网格在没有后端、没有真实 hw.db 时也能完整预览交互。
//
// 与 Tauri 端一样：teacher_id 由“会话态”托管（这里即 `currentUser`），
// 写入函数不接收 teacherId，写入前若未登录由 LoginView 拦截。
import type {
  AssignmentDto,
  ClassDto,
  ClassHeatmapDto,
  CorrectionRowDto,
  KnowledgePointDto,
  KpMasteryView,
  RedoResult,
  ReviewItem,
  StudentDto,
  SubmissionDto,
  UserDto,
  WarningDto,
  WrongQuestionDto,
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
    { id: 1, date: '2026-09-01', title: '第一次作业', subject: '数学', examType: 'homework' },
    { id: 2, date: '2026-09-08', title: '随堂测 1', subject: '数学', examType: 'quiz' },
    { id: 3, date: '2026-09-15', title: '月考', subject: '数学', examType: 'mock' },
  ],
  // 班 2 刻意留空 subject，预览「未填 → 回落类型标签」的分支
  2: [{ id: 4, date: '2026-09-02', title: '第一次作业', subject: '', examType: 'homework' }],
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

export function warnings(_classId: number, subject?: string): WarningDto[] {
  // 演示用：仅给前两个学生挂两条预警（科目筛选与真实后端同语义：按学科前缀过滤）
  const all: WarningDto[] = [
    { studentId: 3, warningId: 'p2p-local-1-0003-Chinese-missing', reason: '语文：缺交 1 次（第一次作业）', severity: 'Medium', status: 'Open', createdAt: '2026-09-02T08:00:00Z' },
    { studentId: 2, warningId: 'p2p-local-1-0002-Math-drop', reason: '数学：连续下降 + 订正逾期', severity: 'High', status: 'Open', createdAt: '2026-09-16T08:00:00Z' },
  ]
  return subject ? all.filter((w) => w.warningId.includes(`-${subject}-`)) : all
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
  subject: string,
  content: string,
  examType: string,
): number {
  const arr = assignmentsMap[classId] ?? (assignmentsMap[classId] = [])
  const id = nextId++
  arr.push({ id, date, title: content, subject, examType })
  assignmentsMap[classId] = [...arr] // 新引用触发刷新
  return id
}

// 注：名单导入在浏览器预览里**不可用**——它依赖 Tauri 原生「打开文件」对话框。
// 这是刻意的设计（导入/导出三条文件交互统一走原生对话框），不是漏实现：
// 假装导入成功只会让老师在校对时才发现名单没进来。所以 mock 里没有 importStudents。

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
      depth: 1,
    },
    {
      kpId: 12,
      kpName: '配方法',
      parentId: 10,
      pMastery: Math.min(1, base + 0.18),
      attempts: 2,
      level: base + 0.18 >= 0.85 ? '已掌握' : base + 0.18 >= 0.6 ? '不稳定' : '未掌握',
      isSystemic: false,
      depth: 1,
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
      depth: 0,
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

// ── 知识点管理（浏览器预览用内存树） ──

let kpSeq = 100
/** mock 存储模型（不含 depth；depth 由 knowledgePoints() 组树时算出）。 */
type KpStored = Omit<KnowledgePointDto, 'depth'>
const kpStore: KpStored[] = [
  { id: 10, subject: '数学', parentId: null, name: '一元二次方程' },
  { id: 11, subject: '数学', parentId: 10, name: '判别式' },
  { id: 12, subject: '数学', parentId: 10, name: '配方法' },
  { id: 13, subject: '物理', parentId: null, name: '力学' },
]

export function knowledgePoints(subject: string): KnowledgePointDto[] {
  // 组树后按 DFS 输出（父在前、子紧随、带 depth），与 Rust 端 list_knowledge_points 同构
  const inSubject = kpStore.filter((k) => k.subject === subject).sort((a, b) => a.id - b.id)
  const childrenOf = (pid: number | null) => inSubject.filter((k) => k.parentId === pid)
  const out: KnowledgePointDto[] = []
  const walk = (pid: number | null, depth: number) => {
    for (const k of childrenOf(pid)) {
      out.push({ ...k, depth })
      walk(k.id, depth + 1)
    }
  }
  walk(null, 0)
  for (const k of inSubject) {
    if (!out.some((o) => o.id === k.id)) out.push({ ...k, depth: 0 }) // 孤儿兜底
  }
  return out
}

export function createKnowledgePoint(
  subject: string,
  parentId: number | null,
  name: string,
): number {
  const trimmed = name.trim()
  if (!trimmed) throw new Error('知识点名称不能为空')
  if (parentId !== null) {
    const p = kpStore.find((k) => k.id === parentId)
    if (!p) throw new Error(`父知识点不存在（id=${parentId}）`)
    if (p.subject !== subject) throw new Error(`父知识点属于「${p.subject}」，不能挂到「${subject}」下`)
  }
  if (kpStore.some((k) => k.subject === subject && k.parentId === parentId && k.name === trimmed)) {
    throw new Error(`同章节下已有同名知识点「${trimmed}」`)
  }
  const id = ++kpSeq
  kpStore.push({ id, subject, parentId, name: trimmed } satisfies KpStored)
  return id
}

export function deleteKnowledgePoint(kpId: number): number {
  const k = kpStore.find((x) => x.id === kpId)
  if (!k) throw new Error(`知识点不存在（id=${kpId}）`)
  const hasRef = reviewStore.some((r) => r.kpId === kpId) || kpStore.some((x) => x.parentId === kpId)
  if (hasRef) throw new Error('该知识点已有练习记录或子节点，删除会连带丢数据，已禁止')
  const idx = kpStore.indexOf(k)
  kpStore.splice(idx, 1)
  return kpId
}

/** mock 订正追踪：3 次作业，覆盖 满/进行中/未开始 三种进度。 */
/** mock 订正追踪：3 次作业，覆盖 满/进行中/未开始 三种进度。 */
export function correctionSummary(_classId: number): CorrectionRowDto[] {
  return [
    { assignmentId: 1, date: '2026-10-01', title: '课时练习6', total: 8, pending: 3, done: 5, reCorrect: 1 },
    { assignmentId: 2, date: '2026-09-28', title: '单元测验', total: 8, pending: 8, done: 0, reCorrect: 0 },
    { assignmentId: 3, date: '2026-09-24', title: '课时练习5', total: 8, pending: 0, done: 8, reCorrect: 0 },
  ]
}

/** mock 班级热力图：3 学生 × 2 考点，错落覆盖 掌握/不稳定/未掌握/系统性薄弱 四种格子。 */
export function classHeatmap(_classId: number, subject: string): ClassHeatmapDto {
  const cell = (p: number, causes: [number, number, number, number], systemic = false) => ({
    pMastery: p,
    attempts: causes.reduce((s, n) => s + n, 0),
    causes: { concept: causes[0], compute: causes[1], read: causes[2], careless: causes[3] },
    isSystemic: systemic,
  })
  const empty = { pMastery: null, attempts: 0, causes: null, isSystemic: false }
  return {
    subject,
    kpIds: [11, 12],
    kpNames: ['判别式', '配方法'],
    rows: [
      {
        studentId: 1,
        name: '张三',
        studentNumber: '2023001',
        cells: [cell(0.18, [3, 0, 0, 1], true), cell(0.42, [0, 2, 1, 0])],
      },
      {
        studentId: 2,
        name: '李四',
        studentNumber: '2023002',
        cells: [cell(0.66, [0, 1, 0, 2]), empty],
      },
      {
        studentId: 3,
        name: '王五',
        studentNumber: '2023003',
        cells: [cell(0.88, [0, 0, 0, 1]), cell(0.55, [1, 0, 1, 0])],
      },
    ],
  }
}

/** P2P 状态（浏览器预览）：演示「已就绪 + 一位待确认同事」的样子。 */
export function p2pStatus(): import('@/types').P2pStatusDto {
  return {
    state: 'on',
    peerId: '12D3KooWMockPreviewPeerId0000000000000000000000',
    displayName: '王老师',
    subject: 'Math',
    startedAt: '09:12:03',
    listenAddrs: ['/ip4/192.168.1.23/tcp/4002/p2p/12D3KooWMock'],
    connection: false,
    connected: 0,
    peerNames: [],
    pending: ['李老师#12D3KooW'],
    trusted: [],
    syncFolder: null,
    lastFileSync: null,
    lastError: null,
    bootError: null,
  }
}
