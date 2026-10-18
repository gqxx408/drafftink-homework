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
class MockRepo implements HwRepo {
    getOverview(x3: number): ClassOverview {
        return MOCK_OVERVIEW;
    }
    getWeekRates(w3: number): DayRate[] {
        return MOCK_WEEK_RATES;
    }
    getCorrectionSlices(v3: number): CorrectionSlice[] {
        return MOCK_CORRECTION_SLICES;
    }
    getAssignments(u3: number): AssignmentSummary[] {
        return MOCK_ASSIGNMENTS;
    }
    getSubmissions(s3: number, t3: number): SubmissionDetail[] {
        return MOCK_SUBMISSIONS_1;
    }
    getAlerts(r3: number): AlertItem[] {
        return MOCK_ALERTS;
    }
    getStudent(p3: number, q3: number): StudentDetail {
        return MOCK_STUDENT_3;
    }
}
let instance: HwRepo = new MockRepo();
export function setRepo(o3: HwRepo): void {
    instance = o3;
}
export function repo(): HwRepo {
    return instance;
}
export function ratio(m3: number, n3: number): number {
    if (n3 <= 0) {
        return 0;
    }
    return m3 / n3;
}
export function filterAssignments(h3: AssignmentSummary[], i3: AssignmentFilter): AssignmentSummary[] {
    switch (i3) {
        case 'missing':
            return h3.filter((l3) => l3.missing > 0);
        case 'pending':
            return h3.filter((k3) => k3.correctionPending > 0);
        case 're':
            return h3.filter((j3) => j3.correctionRe > 0);
        default:
            return h3;
    }
}
export function filterAlerts(b3: AlertItem[], c3: AlertFilter): AlertItem[] {
    switch (c3) {
        case 'missing':
            return b3.filter((g3) => g3.category === '缺交预警' || g3.category === '提交异常');
        case 'pending':
            return b3.filter((f3) => f3.category === '订正逾期');
        case 'fluctuate':
            return b3.filter((e3) => e3.category === '成绩下滑' || e3.category === '成绩波动');
        case 'watch':
            return b3.filter((d3) => d3.severity === 'Low');
        default:
            return b3;
    }
}
export function openAlertCount(z2: AlertItem[]): number {
    return z2.filter((a3) => a3.status === 'Open').length;
}
export function ackedAlertCount(x2: AlertItem[]): number {
    return x2.filter((y2) => y2.status === 'Acknowledged').length;
}
