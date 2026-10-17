import type { ClassOverview, DayRate, CorrectionSlice, AssignmentSummary, SubmissionDetail, AlertItem, StudentDetail, AssignmentFilter, AlertFilter } from './Models';
import { MOCK_OVERVIEW, MOCK_WEEK_RATES, MOCK_CORRECTION_SLICES, MOCK_ASSIGNMENTS, MOCK_SUBMISSIONS_1, MOCK_ALERTS, MOCK_STUDENT_3 } from "@bundle:com.drafftink.homework/entry/ets/common/MockData";
export interface HwRepo {
    getOverview(classId: number): ClassOverview;
    getWeekRates(classId: number): DayRate[];
    getCorrectionSlices(classId: number): CorrectionSlice[];
    getAssignments(classId: number): AssignmentSummary[];
    getSubmissions(classId: number, assignmentId: number): SubmissionDetail[];
    getAlerts(classId: number): AlertItem[];
    getStudent(classId: number, studentId: number): StudentDetail;
}
/** 原型数据实现 —— FFI 接通前用于 1:1 对照设计稿 */
class MockRepo implements HwRepo {
    getOverview(classId: number): ClassOverview {
        return MOCK_OVERVIEW;
    }
    getWeekRates(classId: number): DayRate[] {
        return MOCK_WEEK_RATES;
    }
    getCorrectionSlices(classId: number): CorrectionSlice[] {
        return MOCK_CORRECTION_SLICES;
    }
    getAssignments(classId: number): AssignmentSummary[] {
        return MOCK_ASSIGNMENTS;
    }
    getSubmissions(classId: number, assignmentId: number): SubmissionDetail[] {
        // 原型只做了作业 1 的明细；其余作业沿用同一份，接 FFI 后自然正确
        return MOCK_SUBMISSIONS_1;
    }
    getAlerts(classId: number): AlertItem[] {
        return MOCK_ALERTS;
    }
    getStudent(classId: number, studentId: number): StudentDetail {
        return MOCK_STUDENT_3;
    }
}
let instance: HwRepo = new MockRepo();
/** 切换数据源（FFI 接通后由 entry 初始化时调用 setRepo(new FfiRepo(core))） */
export function setRepo(repo: HwRepo): void {
    instance = repo;
}
export function repo(): HwRepo {
    return instance;
}
/** 提交率百分比 → 0..1 进度（除零保护） */
export function ratio(done: number, total: number): number {
    if (total <= 0) {
        return 0;
    }
    return done / total;
}
/** 作业列表筛选：全部 / 有未交 / 待订正 / 二次订正 */
export function filterAssignments(list: AssignmentSummary[], filter: AssignmentFilter): AssignmentSummary[] {
    switch (filter) {
        case 'missing':
            return list.filter((a) => a.missing > 0);
        case 'pending':
            return list.filter((a) => a.correctionPending > 0);
        case 're':
            return list.filter((a) => a.correctionRe > 0);
        default:
            return list;
    }
}
/** 预警中心筛选：全部 / 提交问题 / 订正问题 / 成绩波动 / 关注 */
export function filterAlerts(list: AlertItem[], filter: AlertFilter): AlertItem[] {
    switch (filter) {
        case 'missing':
            return list.filter((a) => a.category === '缺交预警' || a.category === '提交异常');
        case 'pending':
            return list.filter((a) => a.category === '订正逾期');
        case 'fluctuate':
            return list.filter((a) => a.category === '成绩下滑' || a.category === '成绩波动');
        case 'watch':
            return list.filter((a) => a.severity === 'Low');
        default:
            return list;
    }
}
/** 预警中心：未处理（Open）计数 */
export function openAlertCount(list: AlertItem[]): number {
    return list.filter((a) => a.status === 'Open').length;
}
/** 已处理计数 */
export function ackedAlertCount(list: AlertItem[]): number {
    return list.filter((a) => a.status === 'Acknowledged').length;
}
