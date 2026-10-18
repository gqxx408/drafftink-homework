export const ROUTE_ASSIGNMENT_DETAIL: string = 'AssignmentDetail';
export const ROUTE_STUDENT_DETAIL: string = 'StudentDetail';
export const TAB_DASHBOARD: string = 'dashboard';
export const TAB_ASSIGNMENTS: string = 'assignments';
export const TAB_ALERTS: string = 'alerts';
export const TAB_SETUP: string = 'setup';
let pendingAssignmentId: number = 0;
let pendingStudentId: number = 0;
export function pushAssignmentDetail(v2: NavPathStack, w2: number): void {
    pendingAssignmentId = w2;
    v2.pushPathByName(ROUTE_ASSIGNMENT_DETAIL, null);
}
export function pushStudentDetail(t2: NavPathStack, u2: number): void {
    pendingStudentId = u2;
    t2.pushPathByName(ROUTE_STUDENT_DETAIL, null);
}
export function takeAssignmentId(r2: number): number {
    const s2: number = pendingAssignmentId;
    pendingAssignmentId = 0;
    return s2 > 0 ? s2 : r2;
}
export function takeStudentId(p2: number): number {
    const q2: number = pendingStudentId;
    pendingStudentId = 0;
    return q2 > 0 ? q2 : p2;
}
export function popPage(o2: NavPathStack): void {
    o2.pop();
}
