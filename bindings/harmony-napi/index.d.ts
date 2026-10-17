/* eslint-disable */
// ⚠️ 本文件是手写基线，`cargo build`(napi-build-ohos) 会重新生成并覆盖它。
// 放在仓库里是为了让 ArkTS 在首次构建前就能 `import` 通过类型检查。
// 若字段对不上，以构建产物为准。

export interface CoreConfig {
  dbPath: string;
  businessTz: string;
  dropThreshold: number;
  dropConsecutive: number;
  missingCount: number;
  windowDays: number;
  pageSize: number;
}

export interface AssignmentInput {
  classId: number;
  date: string;
  subject: string;
  title: string;
  examType: WorkType;
}

export interface SubmissionDelta {
  studentNumber: string;
  assignmentId: number;
  field: string;
  value: string | null;
}

export interface SubmissionInput {
  assignmentKey: string;
  status: SubmissionStatus;
  score: number | null;
}

export type Command =
  | { SaveSubmissions: { classId: number; deltas: SubmissionDelta[] } }
  | { AddAssignment: { assignment: AssignmentInput } }
  | { AddClass: { name: string } }
  | { ImportStudents: { classId: number; students: Array<[string, string]> } }
  | { SetTeacherComment: { studentNumber: string; semester: string; text: string } }
  | { AcknowledgeAlert: { warningId: string } }
  | { RecomputeClass: { classId: number } };

export interface AlertDto {
  studentId: number;
  studentNumber: string;
  /** 学生姓名（展示用）。 */
  studentName: string;
  warningId: string;
  reason: string;
  severity: string;
  status: string;
  createdAt: string;
  examType: string;
  subject: string;
}

export interface AlertCursor {
  afterStudentId: number;
  afterWarningId: string;
}

export interface AlertPage {
  items: AlertDto[];
  next: AlertCursor | null;
  count: number;
}

/* ── 班级概览（首页） ── */

export interface ClassOverview {
  className: string;
  totalStudents: number;
  todayAssignments: number;
  todaySubmitted: number;
  todayMissing: number;
  pendingCorrection: number;
  reCorrection: number;
  urgentAlerts: number;
  warnAlerts: number;
  watchAlerts: number;
}

/* ── 作业列表 / 作业详情 ── */

export interface AssignmentSummary {
  id: number;
  date: string;
  title: string;
  subject: string;
  examType: string;
  totalStudents: number;
  submittedCount: number;
  missingCount: number;
  correctionDone: number;
  correctionPending: number;
  correctionRe: number;
  needsCorrection: number;
}

export interface AssignmentCursor {
  afterDate: string;
  afterId: number;
}

export interface AssignmentPage {
  items: AssignmentSummary[];
  next: AssignmentCursor | null;
  count: number;
}

export interface SubmissionDetail {
  studentId: number;
  studentNumber: string;
  studentName: string;
  status: string;
  /** 未录分数为 null，UI 显示「—」 */
  score: string | null;
  correctionStatus: string;
  /** 该生本班预警最高档；无预警为 null */
  topSeverity: string | null;
}

/* ── 学生详情 ── */

export interface StudentRecord {
  assignmentId: number;
  date: string;
  title: string;
  subject: string;
  status: string;
  score: string | null;
  correctionStatus: string;
}

export interface StudentHistory {
  studentId: number;
  studentNumber: string;
  studentName: string;
  /** 该生本班预警最高档；无预警为 null */
  topSeverity: string | null;
  totalAssignments: number;
  submittedCount: number;
  correctionDone: number;
  correctionTotal: number;
  records: StudentRecord[];
}

export interface JobId {
  value: string;
}

export interface Record {
  key: string;
  value: string;
}

export interface CoreEvent {
  kind: EventKind;
  at: string;
  jobId: JobId | null;
  fields: Record[];
  errorCode: string | null;
}

export interface SubscriptionId {
  value: string;
}

export type WorkType =
  | 'Homework'
  | 'Quiz'
  | 'Regular'
  | 'Mock'
  | 'Midterm'
  | 'Final'
  | 'Competition';

export type SubmissionStatus = 'Submitted' | 'Missing';

export type EventKind =
  | 'CoreStarted'
  | 'CoreStopped'
  | 'CommandAccepted'
  | 'CommandFinished'
  | 'CommandFailed'
  | 'AlertChanged'
  | 'Persisted'
  | 'Maintenance'
  | 'Error';

export class HomeworkCore {
  static create(config: CoreConfig): HomeworkCore;
  start(): void;
  submitCommand(cmd: Command): Promise<JobId>;
  cancel(id: JobId): void;
  /** 5 个只读查询。⚠️ 都是**同步阻塞**，ArkTS 侧请放 taskpool 上调用，别在主线程 await。 */
  getAlerts(classId: number, after: AlertCursor | null, limit: number): AlertPage;
  getClassOverview(classId: number): ClassOverview;
  getAssignments(classId: number, after: AssignmentCursor | null, limit: number): AssignmentPage;
  getAssignmentSubmissions(classId: number, assignmentId: number): SubmissionDetail[];
  getStudentHistory(classId: number, studentId: number): StudentHistory;
  /** 首启 Bootstrap（同步，需拿回执）。⚠️ 不走 job 队列——那里只回 JobId，拿不到 classId。 */
  addClassSync(name: string): number;
  importStudentsSync(classId: number, students: Array<[string, string]>): number;
  /** 库里有任何班级吗？首启路由用：false → 先跑 Setup 页。 */
  hasAnyClass(): boolean;
  subscribe(cb: (event: CoreEvent) => void): SubscriptionId;
  unsubscribe(sub: SubscriptionId): void;
  dispose(): void;
}
