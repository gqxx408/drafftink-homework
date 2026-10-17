/**
 * 导航基础设施 —— `Navigation` + `NavPathStack`（API 12 推荐，取代已弃用的 `@ohos.router`）。
 *
 * ## 为什么迁
 *
 * `router.pushUrl` / `replaceUrl` / `getParams` / `back` 在 API 12 已标记弃用，
 * ArkTS 编译器会刷 10 条 WARN，且**没有 per-line 抑制手段**——只能真迁。
 *
 * ## 结构
 *
 * ```
 * Index (@Entry)                          ← 唯一 @Entry
 *   └─ Navigation(pathStack)
 *        ├─ 当前 Tab 内容（Dashboard / AssignmentList / Alerts / Setup）
 *        └─ navDestination(PageMap)       ← 详情页按名入栈
 *             ├─ AssignmentDetail
 *             └─ StudentDetail
 * ```
 *
 * `pathStack` 用 `@Provide('pathStack')` 挂在 Index 上，所有后代
 * （页面与组件）用 `@Consume('pathStack')` 取——比层层传参干净。
 *
 * ⚠️ **`NavPathStack` / `NavDestination` 不需要 import**：它们是 ArkTS 内置的
 * 全局类型/组件（官方样例都直接 `new NavPathStack()`）。
 * 从 `@kit.ArkUI` import 会报「has no exported member 'NavPathStack'」。
 */

/** 路由名（navDestination 的 key） */
export const ROUTE_ASSIGNMENT_DETAIL: string = 'AssignmentDetail';
export const ROUTE_STUDENT_DETAIL: string = 'StudentDetail';

/** Tab key */
export const TAB_DASHBOARD: string = 'dashboard';
export const TAB_ASSIGNMENTS: string = 'assignments';
export const TAB_ALERTS: string = 'alerts';
export const TAB_SETUP: string = 'setup';

// ─────────────────── 入参传递 ───────────────────
//
// 为什么不用 `NavDestination.onReady(ctx)` 取 `ctx.pathInfo.param`：
// 那个字段的类型是 `Object`，ArkTS 的 `arkts-no-any-unknown` 连
// 「赋值给局部变量」都不允许（实测 10605008），要绕过得连做
// `as Record<...>` + `typeof` 收窄，可读性差且易错。
//
// 改成 push 时先把参数存到模块级、页面在 `aboutToAppear()` 里取走。
// NavDestination 页每次入栈都是**新建实例**，aboutToAppear 必然触发，
// 所以不会漏；「取走即清空」也避免陈旧值被二次读到。

let pendingAssignmentId: number = 0;
let pendingStudentId: number = 0;

/** 推入作业详情页 */
export function pushAssignmentDetail(stack: NavPathStack, assignmentId: number): void {
  pendingAssignmentId = assignmentId;
  stack.pushPathByName(ROUTE_ASSIGNMENT_DETAIL, { assignmentId: assignmentId });
}

/** 推入学生详情页 */
export function pushStudentDetail(stack: NavPathStack, studentId: number): void {
  pendingStudentId = studentId;
  stack.pushPathByName(ROUTE_STUDENT_DETAIL, { studentId: studentId });
}

/** 取走作业 id 并清空（0 = 没有待用的入参，用调用方的 fallback） */
export function takeAssignmentId(fallback: number): number {
  const v: number = pendingAssignmentId;
  pendingAssignmentId = 0;
  return v > 0 ? v : fallback;
}

/** 取走学生 id 并清空 */
export function takeStudentId(fallback: number): number {
  const v: number = pendingStudentId;
  pendingStudentId = 0;
  return v > 0 ? v : fallback;
}

/** 出栈（详情页返回） */
export function popPage(stack: NavPathStack): void {
  stack.pop();
}