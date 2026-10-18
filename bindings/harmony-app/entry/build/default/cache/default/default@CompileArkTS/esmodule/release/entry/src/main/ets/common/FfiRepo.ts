import type { ClassOverview, DayRate, DayTotal, CorrectionSlice, AssignmentSummary, SubmissionDetail, AlertItem, StudentDetail, StudentRecord, PendingItem, Severity } from './Models';
import { Level, CorrectionColor } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { HwRepo } from './Repo';
import type { HomeworkCore, ClassOverview as FfiOverview, AssignmentPage as FfiAssignmentPage, AssignmentSummary as FfiAssignmentSummary, SubmissionDetail as FfiSubmissionDetail, StudentHistory as FfiStudentHistory, StudentRecord as FfiStudentRecord, AlertDto } from "@app:com.drafftink.homework/entry/homework_harmony_napi";
const ASSIGNMENT_FETCH_LIMIT: number = 200;
export class FfiRepo implements HwRepo {
    private core: HomeworkCore;
    constructor(n2: HomeworkCore) {
        this.core = n2;
    }
    getOverview(l2: number): ClassOverview {
        const m2: FfiOverview = this.core.getClassOverview(l2);
        return {
            classId: l2,
            className: m2.className,
            studentCount: m2.totalStudents,
            todayAssignmentCount: m2.todayAssignments,
            todaySubmitted: m2.todaySubmitted,
            todayMissing: m2.todayMissing,
            pendingCorrection: m2.pendingCorrection,
            reCorrection: m2.reCorrection,
            urgentAlerts: m2.urgentAlerts,
            warnAlerts: m2.warnAlerts,
            watchAlerts: m2.watchAlerts
        };
    }
    getAssignments(i2: number): AssignmentSummary[] {
        const j2: FfiAssignmentPage = this.core.getAssignments(i2, null, ASSIGNMENT_FETCH_LIMIT);
        return j2.items.map((k2: FfiAssignmentSummary): AssignmentSummary => this.mapAssignment(k2));
    }
    getSubmissions(e2: number, f2: number): SubmissionDetail[] {
        const g2 = this.core.getAssignmentSubmissions(e2, f2);
        return g2.map((h2: FfiSubmissionDetail): SubmissionDetail => ({
            studentId: h2.studentId,
            studentNumber: h2.studentNumber,
            studentName: h2.studentName,
            score: h2.score === null ? '—' : h2.score,
            status: h2.status,
            correctionStatus: h2.correctionStatus,
            topSeverity: this.asSeverity(h2.topSeverity)
        }));
    }
    getAlerts(b2: number): AlertItem[] {
        const c2 = this.core.getAlerts(b2, null, ASSIGNMENT_FETCH_LIMIT);
        return c2.items.map((d2: AlertDto): AlertItem => ({
            studentId: d2.studentId,
            studentNumber: d2.studentNumber,
            studentName: d2.studentName,
            warningId: d2.warningId,
            reason: d2.reason,
            severity: this.asSeverity(d2.severity) as Severity,
            status: d2.status,
            createdAt: this.relativeTime(d2.createdAt),
            subject: d2.subject,
            examType: d2.examType,
            category: this.categoryOf(d2.reason)
        }));
    }
    getStudent(w1: number, x1: number): StudentDetail {
        const y1: FfiStudentHistory = this.core.getStudentHistory(w1, x1);
        const z1: StudentRecord[] = y1.records.map((a2: FfiStudentRecord) => this.mapRecord(a2));
        return {
            studentId: y1.studentId,
            studentNumber: y1.studentNumber,
            name: y1.studentName,
            severity: this.asSeverity(y1.topSeverity),
            stat: {
                assignmentCount: y1.totalAssignments,
                submitted: y1.submittedCount,
                submittedRate: this.percent(y1.submittedCount, y1.totalAssignments),
                correctionDone: y1.correctionDone,
                correctionRate: this.percent(y1.correctionDone, y1.submittedCount)
            },
            pendingItems: this.pendingOf(z1),
            history: z1
        };
    }
    getWeekRates(o1: number): DayRate[] {
        const p1 = this.getAssignments(o1);
        const q1 = new Map<string, DayTotal>();
        for (const u1 of p1) {
            const v1 = q1.get(u1.date);
            if (v1) {
                v1.submitted += u1.submitted;
                v1.total += u1.totalStudents;
            }
            else {
                q1.set(u1.date, { submitted: u1.submitted, total: u1.totalStudents });
            }
        }
        const r1: string[] = Array.from(q1.keys()).reverse().slice(-5);
        return r1.map((s1: string): DayRate => {
            const t1 = q1.get(s1) as DayTotal;
            return { day: this.weekdayOf(s1), rate: this.percent(t1.submitted, t1.total) };
        });
    }
    getCorrectionSlices(g1: number): CorrectionSlice[] {
        const h1 = this.getAssignments(g1);
        let i1 = 0;
        let j1 = 0;
        let k1 = 0;
        let l1 = 0;
        for (const n1 of h1) {
            i1 += n1.correctionDone;
            j1 += n1.correctionPending;
            k1 += n1.correctionRe;
            l1 += n1.submitted;
        }
        const m1 = Math.max(0, l1 - i1 - j1 - k1);
        return [
            { label: '已订正', count: i1, color: CorrectionColor.DONE },
            { label: '待订正', count: j1, color: CorrectionColor.PENDING },
            { label: '二次订正', count: k1, color: CorrectionColor.RE },
            { label: '无需订正', count: m1, color: CorrectionColor.NONE }
        ];
    }
    private mapAssignment(f1: FfiAssignmentSummary): AssignmentSummary {
        return {
            id: f1.id,
            title: f1.title,
            subject: f1.subject,
            date: f1.date,
            examType: f1.examType,
            totalStudents: f1.totalStudents,
            submitted: f1.submittedCount,
            missing: f1.missingCount,
            correctionDone: f1.correctionDone,
            correctionPending: f1.correctionPending,
            correctionRe: f1.correctionRe
        };
    }
    private mapRecord(e1: FfiStudentRecord): StudentRecord {
        return {
            assignmentId: e1.assignmentId,
            date: e1.date.length >= 10 ? e1.date.substring(5) : e1.date,
            subject: e1.subject,
            title: e1.title,
            status: e1.status,
            score: e1.score === null ? '—' : e1.score,
            correctionStatus: e1.correctionStatus
        };
    }
    private pendingOf(b1: StudentRecord[]): PendingItem[] {
        const c1: PendingItem[] = [];
        for (const d1 of b1) {
            if (d1.correctionStatus === '待订正' || d1.correctionStatus === '二次订正') {
                c1.push({ subject: d1.subject, title: d1.title, dueHint: d1.correctionStatus });
            }
        }
        return c1;
    }
    private asSeverity(a1: string | null): Severity | null {
        if (a1 === 'High' || a1 === 'Medium' || a1 === 'Low') {
            return a1;
        }
        return null;
    }
    private percent(y: number, z: number): number {
        if (z <= 0) {
            return 0;
        }
        return Math.round((y * 100) / z);
    }
    private weekdayOf(u: string): string {
        const v = new Date(u.replace(/-/g, '/'));
        const w: string[] = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
        const x = v.getDay();
        return w[x];
    }
    private relativeTime(o: string): string {
        const p = Date.parse(o.replace(' ', 'T'));
        if (isNaN(p)) {
            return o;
        }
        const q = new Date();
        const r = (t: Date): number => new Date(t.getFullYear(), t.getMonth(), t.getDate()).getTime();
        const s = Math.round((r(q) - r(new Date(p))) / 86400000);
        if (s <= 0) {
            return `今天 ${new Date(p).getHours().toString().padStart(2, '0')}:${new Date(p).getMinutes().toString().padStart(2, '0')}`;
        }
        if (s === 1) {
            return '昨天';
        }
        return `${s} 天前`;
    }
    private categoryOf(n: string): string {
        if (n.indexOf('缺交') >= 0 || n.indexOf('未交') >= 0) {
            return '缺交预警';
        }
        if (n.indexOf('下滑') >= 0) {
            return '成绩下滑';
        }
        if (n.indexOf('订正') >= 0) {
            return '订正逾期';
        }
        if (n.indexOf('波动') >= 0) {
            return '成绩波动';
        }
        return '其他';
    }
}
export const ALERT_URGENT: string = Level.URGENT;
