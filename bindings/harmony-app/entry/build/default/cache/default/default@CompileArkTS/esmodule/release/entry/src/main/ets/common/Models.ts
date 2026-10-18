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
export interface CorrectionSlice {
    label: string;
    count: number;
    color: string;
}
export interface DayRate {
    day: string;
    rate: number;
}
export interface DayTotal {
    submitted: number;
    total: number;
}
export interface AssignmentSummary {
    id: number;
    title: string;
    subject: string;
    date: string;
    examType: string;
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
    score: string;
    status: string;
    correctionStatus: string;
    topSeverity: Severity | null;
}
export interface AlertItem {
    studentId: number;
    studentNumber: string;
    studentName: string;
    warningId: string;
    reason: string;
    severity: Severity;
    status: string;
    createdAt: string;
    subject: string;
    examType: string;
    category: string;
}
export interface StudentStat {
    assignmentCount: number;
    submitted: number;
    submittedRate: number;
    correctionDone: number;
    correctionRate: number;
}
export interface StudentRecord {
    assignmentId: number;
    date: string;
    subject: string;
    title: string;
    status: string;
    score: string;
    correctionStatus: string;
}
export interface PendingItem {
    subject: string;
    title: string;
    dueHint: string;
}
export interface StudentDetail {
    studentId: number;
    studentNumber: string;
    name: string;
    severity: Severity | null;
    stat: StudentStat;
    pendingItems: PendingItem[];
    history: StudentRecord[];
}
export type AssignmentFilter = 'all' | 'missing' | 'pending' | 're';
export type AlertFilter = 'all' | 'missing' | 'pending' | 'fluctuate' | 'watch';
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
