import type { ClassOverview, DayRate, DayTotal, CorrectionSlice, AssignmentSummary, SubmissionDetail, AlertItem, StudentDetail, StudentRecord, PendingItem, Severity } from './Models';
import { Level, CorrectionColor } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { HwRepo } from './Repo';
import type { HomeworkCore, ClassOverview as FfiOverview, AssignmentPage as FfiAssignmentPage, AssignmentSummary as FfiAssignmentSummary, SubmissionDetail as FfiSubmissionDetail, StudentHistory as FfiStudentHistory, StudentRecord as FfiStudentRecord, AlertDto } from "@app:com.drafftink.homework/entry/homework_harmony_napi";
/** 单次拉多少条作业（推导周趋势/订正概览要全量；移动端量小，够用） */
const ASSIGNMENT_FETCH_LIMIT: number = 200;
export class FfiRepo implements HwRepo {
    private core: HomeworkCore;
    constructor(core: HomeworkCore) {
        this.core = core;
    }
    // ─────────────────────── 直接来自 FFI ───────────────────────
    getOverview(classId: number): ClassOverview {
        const o: FfiOverview = this.core.getClassOverview(classId);
        return {
            classId: classId,
            className: o.className,
            studentCount: o.totalStudents,
            todayAssignmentCount: o.todayAssignments,
            todaySubmitted: o.todaySubmitted,
            todayMissing: o.todayMissing,
            pendingCorrection: o.pendingCorrection,
            reCorrection: o.reCorrection,
            urgentAlerts: o.urgentAlerts,
            warnAlerts: o.warnAlerts,
            watchAlerts: o.watchAlerts
        };
    }
    getAssignments(classId: number): AssignmentSummary[] {
        const page: FfiAssignmentPage = this.core.getAssignments(classId, null, ASSIGNMENT_FETCH_LIMIT);
        return page.items.map((a: FfiAssignmentSummary): AssignmentSummary => this.mapAssignment(a));
    }
    getSubmissions(classId: number, assignmentId: number): SubmissionDetail[] {
        const list = this.core.getAssignmentSubmissions(classId, assignmentId);
        // ⚠️ ArkTS：箭头函数返回对象字面量必须**显式标注返回类型**为具名接口
        return list.map((s: FfiSubmissionDetail): SubmissionDetail => ({
            studentId: s.studentId,
            studentNumber: s.studentNumber,
            studentName: s.studentName,
            score: s.score === null ? '—' : s.score,
            status: s.status,
            correctionStatus: s.correctionStatus,
            topSeverity: this.asSeverity(s.topSeverity)
        }));
    }
    getAlerts(classId: number): AlertItem[] {
        const page = this.core.getAlerts(classId, null, ASSIGNMENT_FETCH_LIMIT);
        return page.items.map((a: AlertDto): AlertItem => ({
            studentId: a.studentId,
            studentNumber: a.studentNumber,
            studentName: a.studentName,
            warningId: a.warningId,
            reason: a.reason,
            severity: this.asSeverity(a.severity) as Severity,
            status: a.status,
            createdAt: this.relativeTime(a.createdAt),
            subject: a.subject,
            examType: a.examType,
            category: this.categoryOf(a.reason)
        }));
    }
    getStudent(classId: number, studentId: number): StudentDetail {
        const h: FfiStudentHistory = this.core.getStudentHistory(classId, studentId);
        const history: StudentRecord[] = h.records.map((r: FfiStudentRecord) => this.mapRecord(r));
        return {
            studentId: h.studentId,
            studentNumber: h.studentNumber,
            name: h.studentName,
            severity: this.asSeverity(h.topSeverity),
            stat: {
                assignmentCount: h.totalAssignments,
                submitted: h.submittedCount,
                submittedRate: this.percent(h.submittedCount, h.totalAssignments),
                correctionDone: h.correctionDone,
                correctionRate: this.percent(h.correctionDone, h.submittedCount)
            },
            // 订正追踪：从历史里挑出「还没订正完」的（Rust 无独立接口，但记录里有状态）
            pendingItems: this.pendingOf(history),
            history: history
        };
    }
    // ─────────────────────── 由作业列表推导 ───────────────────────
    /**
     * 本周提交率 —— 取最近 5 个有作业的日期，每天的 submitted/total。
     *
     * ⚠️ 这是**展示口径**的推导：Rust 没有「按天聚合」的接口，而它给的所有字段
     * 都在 `assignment_page` 里。真按天聚合（跨多次作业汇总）需要 Rust 侧加接口。
     */
    getWeekRates(classId: number): DayRate[] {
        const list = this.getAssignments(classId);
        // ⚠️ ArkTS 禁止内联对象类型（`Map<string, {...}>`）→ 用具名接口 DayTotal
        const byDate = new Map<string, DayTotal>();
        // list 已按 date DESC；倒序灌入，最后反转成时间正序
        for (const a of list) {
            const cur = byDate.get(a.date);
            if (cur) {
                cur.submitted += a.submitted;
                cur.total += a.totalStudents;
            }
            else {
                byDate.set(a.date, { submitted: a.submitted, total: a.totalStudents });
            }
        }
        const days: string[] = Array.from(byDate.keys()).reverse().slice(-5);
        return days.map((d: string): DayRate => {
            const v = byDate.get(d) as DayTotal;
            return { day: this.weekdayOf(d), rate: this.percent(v.submitted, v.total) };
        });
    }
    /** 订正概览四段：把每次作业的订正计数累加（无需订正 = 已交 - 三种订正）。 */
    getCorrectionSlices(classId: number): CorrectionSlice[] {
        const list = this.getAssignments(classId);
        let done = 0;
        let pending = 0;
        let re = 0;
        let submitted = 0;
        for (const a of list) {
            done += a.correctionDone;
            pending += a.correctionPending;
            re += a.correctionRe;
            submitted += a.submitted;
        }
        const none = Math.max(0, submitted - done - pending - re);
        return [
            { label: '已订正', count: done, color: CorrectionColor.DONE },
            { label: '待订正', count: pending, color: CorrectionColor.PENDING },
            { label: '二次订正', count: re, color: CorrectionColor.RE },
            { label: '无需订正', count: none, color: CorrectionColor.NONE }
        ];
    }
    // ─────────────────────── 私有：字段搬运与推导 ───────────────────────
    private mapAssignment(a: FfiAssignmentSummary): AssignmentSummary {
        return {
            id: a.id,
            title: a.title,
            subject: a.subject,
            date: a.date,
            examType: a.examType,
            totalStudents: a.totalStudents,
            submitted: a.submittedCount,
            missing: a.missingCount,
            correctionDone: a.correctionDone,
            correctionPending: a.correctionPending,
            correctionRe: a.correctionRe
        };
    }
    private mapRecord(r: FfiStudentRecord): StudentRecord {
        return {
            assignmentId: r.assignmentId,
            // 原型时间轴只显示 MM-DD；Rust 给的是 YYYY-MM-DD
            date: r.date.length >= 10 ? r.date.substring(5) : r.date,
            subject: r.subject,
            title: r.title,
            status: r.status,
            score: r.score === null ? '—' : r.score,
            correctionStatus: r.correctionStatus
        };
    }
    /** 未订正完的记录 → 订正追踪待办 */
    private pendingOf(history: StudentRecord[]): PendingItem[] {
        const out: PendingItem[] = [];
        for (const r of history) {
            if (r.correctionStatus === '待订正' || r.correctionStatus === '二次订正') {
                out.push({ subject: r.subject, title: r.title, dueHint: r.correctionStatus });
            }
        }
        return out;
    }
    /** 把 Rust 的 `Option<String>` 档位收敛成强类型；非法值回落 null，不编造 */
    private asSeverity(s: string | null): Severity | null {
        if (s === 'High' || s === 'Medium' || s === 'Low') {
            return s;
        }
        return null;
    }
    private percent(part: number, whole: number): number {
        if (whole <= 0) {
            return 0;
        }
        return Math.round((part * 100) / whole);
    }
    /** YYYY-MM-DD → 周几 */
    private weekdayOf(date: string): string {
        const d = new Date(date.replace(/-/g, '/'));
        const names: string[] = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
        const idx = d.getDay();
        return names[idx];
    }
    /**
     * RFC3339 → 相对时间文案（今天 / 昨天 / N 天前）。
     * ⚠️ 这里用设备本地时钟做「人性化」展示；**不影响判定**（判定的窗口切分
     * 已在 Rust 侧按业务时区完成），所以可以接受设备时区。
     */
    private relativeTime(rfc3339: string): string {
        const t = Date.parse(rfc3339.replace(' ', 'T'));
        if (isNaN(t)) {
            return rfc3339;
        }
        const now = new Date();
        const startOf = (d: Date): number => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
        const days = Math.round((startOf(now) - startOf(new Date(t))) / 86400000);
        if (days <= 0) {
            return `今天 ${new Date(t).getHours().toString().padStart(2, '0')}:${new Date(t).getMinutes().toString().padStart(2, '0')}`;
        }
        if (days === 1) {
            return '昨天';
        }
        return `${days} 天前`;
    }
    /**
     * 由 reason 文案推断预警类别标签。
     *
     * ⚠️ **这是权宜之计**：Rust 的 AlertDto 没有独立的 `category` 字段，
     * 只有人类可读的 `reason`。要根治应让 Rust 侧在 DTO 里加 `category`
     * （与 domain 的预警原因枚举同源），这里的关键词推断就该删掉。
     */
    private categoryOf(reason: string): string {
        if (reason.indexOf('缺交') >= 0 || reason.indexOf('未交') >= 0) {
            return '缺交预警';
        }
        if (reason.indexOf('下滑') >= 0) {
            return '成绩下滑';
        }
        if (reason.indexOf('订正') >= 0) {
            return '订正逾期';
        }
        if (reason.indexOf('波动') >= 0) {
            return '成绩波动';
        }
        return '其他';
    }
}
/** 预警色（供 UI 直接用） */
export const ALERT_URGENT: string = Level.URGENT;
