/**
 * 数据模型。
 *
 * ⚠️ 字段命名对齐原型（Android 侧）语义，但**值全部来自 homework-core 判定层**
 * （经 FFI），不是前端自造的统计——这也是双端一致（提示词 §8）的前提。
 */
/** 预警等级 —— 与 Rust `DtoSeverity` 同源 */
export type Severity = 'High' | 'Medium' | 'Low';
export interface ClassOverview {
    classId: number;
    className: string;
    studentCount: number;
    todayAssignmentCount: number;
    todaySubmitted: number;
    todayMissing: number;
    pendingCorrection: number;
    reCorrection: number;
    urgentAlerts: number;
    warnAlerts: number;
    watchAlerts: number;
}
/** 首页「订正概览」分段条的一段 */
export interface CorrectionSlice {
    label: string;
    count: number;
    color: string;
}
/** 首页「本周提交率」柱状图 */
export interface DayRate {
    day: string;
    rate: number; // 0..100
}
/** 按天聚合的提交数（getWeekRates 推导用，非 DTO） */
export interface DayTotal {
    submitted: number;
    total: number;
}
export interface AssignmentSummary {
    id: number;
    title: string;
    subject: string;
    date: string; // YYYY-MM-DD
    examType: string; // 随堂测 / 回家作业 / 月考/模拟 …
    totalStudents: number;
    submitted: number;
    missing: number;
    correctionDone: number;
    correctionPending: number;
    correctionRe: number;
}
export interface SubmissionDetail {
    studentId: number;
    studentNumber: string;
    studentName: string;
    score: string; // '—' 表示未录
    status: string; // 已交 / 未交 / 补交 / 免做
    correctionStatus: string; // 已订正 / 待订正 / 二次订正 / 无需订正
    topSeverity: Severity | null; // 该生本班最高预警档，无则 null
}
export interface AlertItem {
    studentId: number;
    studentNumber: string;
    studentName: string;
    warningId: string;
    reason: string;
    severity: Severity;
    status: string; // Open / Acknowledged
    createdAt: string; // 展示用相对时间文本
    subject: string;
    examType: string;
    /** 预警类别标签，如「缺交预警」「成绩下滑」「订正逾期」「成绩波动」 */
    category: string;
}
export interface StudentStat {
    assignmentCount: number;
    submitted: number;
    submittedRate: number; // 0..100
    correctionDone: number;
    correctionRate: number; // 0..100
}
export interface StudentRecord {
    assignmentId: number;
    date: string; // MM-DD（时间轴展示）
    subject: string;
    title: string;
    status: string;
    score: string;
    correctionStatus: string;
}
/**
 * 订正追踪待办（学生详情页）。
 *
 * ⚠️ 必须是**具名接口**：ArkTS 禁止 `Array<{ ... }>` 这类内联对象类型
 * （arkts-no-obj-literals-as-types），也禁止无类型对象字面量
 * （arkts-no-untyped-obj-literals）。所有结构化数据都要落到具名 class/interface 上。
 */
export interface PendingItem {
    subject: string;
    title: string;
    dueHint: string;
}
export interface StudentDetail {
    studentId: number;
    studentNumber: string;
    name: string;
    severity: Severity | null; // 无预警则 null
    stat: StudentStat;
    pendingItems: PendingItem[];
    history: StudentRecord[];
}
/** 筛选页签 */
export type AssignmentFilter = 'all' | 'missing' | 'pending' | 're';
export type AlertFilter = 'all' | 'missing' | 'pending' | 'fluctuate' | 'watch';
// ─────────────────────────────────────────────────────────────
// 空对象工厂
//
// ⚠️ 为什么需要它们：ArkTS **禁止** `{} as SomeInterface`
// （arkts-no-structural-typing 结构类型化 + arkts-no-untyped-obj-literals
// 无类型对象字面量）。`@Prop`/`@State` 的默认值必须是**逐字段**满足接口的真对象，
// 所以每个接口配一个工厂函数。
//
// 这些是「空占位」：真数据一到就会被整体替换，不会出现在最终 UI 里。
// ─────────────────────────────────────────────────────────────
export function emptyClassOverview(): ClassOverview {
    return {
        classId: 0,
        className: '',
        studentCount: 0,
        todayAssignmentCount: 0,
        todaySubmitted: 0,
        todayMissing: 0,
        pendingCorrection: 0,
        reCorrection: 0,
        urgentAlerts: 0,
        warnAlerts: 0,
        watchAlerts: 0
    };
}
export function emptyAssignmentSummary(): AssignmentSummary {
    return {
        id: 0,
        title: '',
        subject: '',
        date: '',
        examType: '',
        totalStudents: 0,
        submitted: 0,
        missing: 0,
        correctionDone: 0,
        correctionPending: 0,
        correctionRe: 0
    };
}
export function emptySubmissionDetail(): SubmissionDetail {
    return {
        studentId: 0,
        studentNumber: '',
        studentName: '',
        score: '—',
        status: '',
        correctionStatus: '',
        topSeverity: null
    };
}
export function emptyStudentRecord(): StudentRecord {
    return {
        assignmentId: 0,
        date: '',
        subject: '',
        title: '',
        status: '',
        score: '—',
        correctionStatus: ''
    };
}
export function emptyAlertItem(): AlertItem {
    return {
        studentId: 0,
        studentNumber: '',
        studentName: '',
        warningId: '',
        reason: '',
        severity: 'Low',
        status: 'Open',
        createdAt: '',
        subject: '',
        examType: '',
        category: ''
    };
}
