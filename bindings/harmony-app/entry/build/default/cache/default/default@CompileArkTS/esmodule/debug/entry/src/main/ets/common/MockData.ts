import type { ClassOverview, DayRate, AssignmentSummary, SubmissionDetail, AlertItem, StudentDetail, CorrectionSlice, PendingItem } from './Models';
import { Level, CorrectionColor, StatusColor } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
export const CLASS_ID: number = 1;
export const MOCK_OVERVIEW: ClassOverview = {
    classId: CLASS_ID,
    className: '初三（2）班',
    studentCount: 42,
    todayAssignmentCount: 3,
    todaySubmitted: 38,
    todayMissing: 4,
    pendingCorrection: 15,
    reCorrection: 3,
    urgentAlerts: 2,
    warnAlerts: 3,
    watchAlerts: 1
};
export const MOCK_WEEK_RATES: DayRate[] = [
    { day: '周一', rate: 95 },
    { day: '周二', rate: 90 },
    { day: '周三', rate: 88 },
    { day: '周四', rate: 92 },
    { day: '周五', rate: 86 }
];
export const MOCK_CORRECTION_SLICES: CorrectionSlice[] = [
    { label: '已订正', count: 28, color: CorrectionColor.DONE },
    { label: '待订正', count: 10, color: CorrectionColor.PENDING },
    { label: '二次订正', count: 2, color: CorrectionColor.RE },
    { label: '无需订正', count: 0, color: CorrectionColor.NONE }
];
/** 首页「需要关注」：按严重度降序取前 N */
export const MOCK_ALERTS: AlertItem[] = [
    {
        studentId: 1, studentNumber: '20260103', studentName: '王浩然',
        warningId: 'w-1', reason: '连续2次数学缺交，下滑18分', severity: 'High', status: 'Open',
        createdAt: '今天 09:20', subject: '数学', examType: '随堂测', category: '缺交预警'
    },
    {
        studentId: 6, studentNumber: '20260107', studentName: '赵子轩',
        warningId: 'w-2', reason: '数学成绩连续下滑：92→75→68', severity: 'High', status: 'Open',
        createdAt: '今天 08:15', subject: '数学', examType: '月考', category: '成绩下滑'
    },
    {
        studentId: 4, studentNumber: '20260104', studentName: '刘雨萱',
        warningId: 'w-3', reason: '语文作业待订正已超3天', severity: 'Medium', status: 'Open',
        createdAt: '昨天 16:30', subject: '语文', examType: '回家作业', category: '订正逾期'
    },
    {
        studentId: 10, studentNumber: '20260110', studentName: '吴佳怡',
        warningId: 'w-4', reason: '英语作业未交，本周第2次', severity: 'Medium', status: 'Open',
        createdAt: '昨天 14:00', subject: '英语', examType: '随堂测', category: '缺交预警'
    },
    {
        studentId: 12, studentNumber: '20260112', studentName: '孙雨彤',
        warningId: 'w-5', reason: '物理成绩较均值低12分', severity: 'Low', status: 'Open',
        createdAt: '2 天前', subject: '物理', examType: '常规', category: '成绩波动'
    },
    {
        studentId: 1, studentNumber: '20260101', studentName: '张明轩',
        warningId: 'w-6', reason: '化学成绩小幅波动，关注即可', severity: 'Low', status: 'Acknowledged',
        createdAt: '3 天前', subject: '化学', examType: '常规', category: '成绩波动'
    }
];
export const MOCK_ASSIGNMENTS: AssignmentSummary[] = [
    {
        id: 1, title: '数学单元测试', subject: '数学', date: '2026-10-06', examType: '随堂测',
        totalStudents: 42, submitted: 40, missing: 2,
        correctionDone: 28, correctionPending: 10, correctionRe: 2
    },
    {
        id: 2, title: '语文文言文练习', subject: '语文', date: '2026-10-05', examType: '回家作业',
        totalStudents: 42, submitted: 38, missing: 4,
        correctionDone: 30, correctionPending: 6, correctionRe: 1
    },
    {
        id: 3, title: '英语完形填空', subject: '英语', date: '2026-10-04', examType: '随堂测',
        totalStudents: 42, submitted: 42, missing: 0,
        correctionDone: 35, correctionPending: 5, correctionRe: 0
    },
    {
        id: 4, title: '物理电学实验报告', subject: '物理', date: '2026-10-03', examType: '常规',
        totalStudents: 42, submitted: 35, missing: 7,
        correctionDone: 20, correctionPending: 12, correctionRe: 3
    },
    {
        id: 5, title: '化学方程式配平', subject: '化学', date: '2026-10-02', examType: '常规',
        totalStudents: 42, submitted: 41, missing: 1,
        correctionDone: 38, correctionPending: 3, correctionRe: 0
    },
    {
        id: 6, title: '月考数学', subject: '数学', date: '2026-09-30', examType: '月考/模拟',
        totalStudents: 42, submitted: 32, missing: 10,
        correctionDone: 22, correctionPending: 8, correctionRe: 2
    }
];
/** 作业 1「数学单元测试」的提交明细 */
export const MOCK_SUBMISSIONS_1: SubmissionDetail[] = [
    { studentId: 1, studentNumber: '20260101', studentName: '张明轩', score: '92', status: '已交', correctionStatus: '已订正', topSeverity: null },
    { studentId: 2, studentNumber: '20260102', studentName: '李思琪', score: '88', status: '已交', correctionStatus: '已订正', topSeverity: null },
    { studentId: 3, studentNumber: '20260103', studentName: '王浩然', score: '—', status: '未交', correctionStatus: '无需订正', topSeverity: 'High' },
    { studentId: 4, studentNumber: '20260104', studentName: '刘雨萱', score: '76', status: '已交', correctionStatus: '待订正', topSeverity: null },
    { studentId: 5, studentNumber: '20260105', studentName: '陈志远', score: '85', status: '补交', correctionStatus: '无需订正', topSeverity: null },
    { studentId: 6, studentNumber: '20260106', studentName: '杨雪婷', score: '95', status: '已交', correctionStatus: '已订正', topSeverity: null },
    { studentId: 7, studentNumber: '20260107', studentName: '赵子轩', score: '68', status: '已交', correctionStatus: '二次订正', topSeverity: 'High' },
    { studentId: 8, studentNumber: '20260108', studentName: '黄诗涵', score: '—', status: '免做', correctionStatus: '无需订正', topSeverity: null },
    { studentId: 9, studentNumber: '20260109', studentName: '周俊杰', score: '82', status: '已交', correctionStatus: '无需订正', topSeverity: null },
    { studentId: 10, studentNumber: '20260110', studentName: '吴佳怡', score: '—', status: '未交', correctionStatus: '无需订正', topSeverity: null },
    { studentId: 11, studentNumber: '20260111', studentName: '徐明辉', score: '90', status: '已交', correctionStatus: '已订正', topSeverity: null },
    { studentId: 12, studentNumber: '20260112', studentName: '孙雨彤', score: '78', status: '已交', correctionStatus: '已订正', topSeverity: null }
];
// ⚠️ ArkTS 要求数组字面量元素类型可推断 → 提成具名 const，标注 PendingItem[]
const MOCK_STUDENT_3_PENDING: PendingItem[] = [
    { subject: '语文', title: '语文文言文练习', dueHint: '逾期2天' },
    { subject: '英语', title: '英语完形填空', dueHint: '今天到期' }
];
export const MOCK_STUDENT_3: StudentDetail = {
    studentId: 3,
    studentNumber: '20260103',
    name: '王浩然',
    severity: 'High',
    stat: {
        assignmentCount: 8,
        submitted: 6,
        submittedRate: 75,
        correctionDone: 3,
        correctionRate: 50
    },
    pendingItems: MOCK_STUDENT_3_PENDING,
    history: [
        { assignmentId: 1, date: '10-06', subject: '数学', title: '数学单元测试', status: '未交', score: '—', correctionStatus: '无需订正' },
        { assignmentId: 2, date: '10-05', subject: '语文', title: '语文文言文练习', status: '已交', score: '76', correctionStatus: '待订正' },
        { assignmentId: 3, date: '10-04', subject: '数学', title: '数学随堂测', status: '已交', score: '68', correctionStatus: '二次订正' },
        { assignmentId: 4, date: '10-03', subject: '物理', title: '物理电学实验报告', status: '已交', score: '—', correctionStatus: '已订正' },
        { assignmentId: 5, date: '10-02', subject: '化学', title: '化学方程式配平', status: '已交', score: '72', correctionStatus: '已订正' },
        { assignmentId: 6, date: '09-30', subject: '数学', title: '月考数学', status: '已交', score: '—', correctionStatus: '已订正' },
        { assignmentId: 7, date: '09-28', subject: '历史', title: '历史论述题', status: '补交', score: '75', correctionStatus: '无需订正' },
        { assignmentId: 8, date: '09-26', subject: '地理', title: '地理填图练习', status: '已交', score: '82', correctionStatus: '无需订正' }
    ]
};
export const OK_COLOR: string = StatusColor.SUBMITTED;
export const URGENT_COLOR: string = Level.URGENT;
