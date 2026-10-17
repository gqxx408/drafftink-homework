/**
 * 根页面 —— 全 App 唯一的 `@Entry`。
 *
 * 职责三件：
 * 1. **提供 pathStack**（`@Provide`），所有后代 `@Consume` 取用
 * 2. **首启分流**：库里没有班级 → Setup；否则 → Dashboard
 * 3. **Tab 切换**：概览 / 作业 / 预警（详情页走 navDestination 入栈，不占 Tab）
 *
 * 迁移前这里是 6 个独立 `@Entry` + `@ohos.router`；现在收敛成一个根，
 * 详情页改为 `navDestination` 注册，消掉 10 条 router 弃用警告。
 */

import { Skeleton } from '../common/Theme';
import { hasAnyClass } from '../common/Bootstrap';
import {
  TAB_DASHBOARD, TAB_ASSIGNMENTS, TAB_ALERTS, TAB_SETUP,
  ROUTE_ASSIGNMENT_DETAIL, ROUTE_STUDENT_DETAIL
} from '../common/Nav';
import { BottomNav, NavTab } from '../components/Chrome';
import { DashboardPage } from './Dashboard';
import { AssignmentListPage } from './AssignmentList';
import { AlertsPage } from './Alerts';
import { SetupPage } from './Setup';
import { AssignmentDetailPage } from './AssignmentDetail';
import { StudentDetailPage } from './StudentDetail';

@Entry
@Component
struct Index {
  @Provide('pathStack') pathStack: NavPathStack = new NavPathStack();
  /** 当前 Tab；首启时由 hasAnyClass() 决定是 setup 还是 dashboard */
  @State private tab: string = TAB_DASHBOARD;

  private tabs: NavTab[] = [
    new NavTab(TAB_DASHBOARD, '📊', '概览'),
    new NavTab(TAB_ASSIGNMENTS, '📝', '作业'),
    new NavTab(TAB_ALERTS, '⚠️', '预警')
  ];

  aboutToAppear() {
    // 首启分流：库里有班 → Dashboard；空库 → Setup 建班导学生。
    // ⚠️ 这里失败不抛：catch 后回落 Setup（让用户手工建班），比白屏好。
    try {
      this.tab = hasAnyClass() ? TAB_DASHBOARD : TAB_SETUP;
    } catch (e) {
      console.error(`[homework] 首启探测失败，回落 Setup：${e}`);
      this.tab = TAB_SETUP;
    }
  }

  build() {
    Column() {
      Navigation(this.pathStack) {
        // ── 当前 Tab 的内容（详情页会压在它上面） ──
        Stack() {
          if (this.tab === TAB_SETUP) {
            SetupPage({ onDone: () => { this.tab = TAB_DASHBOARD; } })
          } else if (this.tab === TAB_ASSIGNMENTS) {
            AssignmentListPage()
          } else if (this.tab === TAB_ALERTS) {
            AlertsPage()
          } else {
            DashboardPage({
              onOpenAssignments: () => { this.tab = TAB_ASSIGNMENTS; }
            })
          }
        }
        .width('100%')
        .height('100%')
      }
      .navDestination(this.PageMap)
      .hideTitleBar(true)
      .mode(NavigationMode.Auto)
      .width('100%')
      .layoutWeight(1)

      // Setup 页不显示底部 Tab（还没数据，切过去没意义）
      if (this.tab !== TAB_SETUP) {
        BottomNav({
          active: this.tab,
          tabs: this.tabs,
          onSelect: (key: string) => { this.tab = key; }
        })
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor(Skeleton.BG)
  }

  /**
   * navDestination 注册表：按路由名渲染对应页面。
   *
   * ⚠️ 详情页必须包在 `NavDestination` 里（子页面根组件的要求）；
   * 入参经 `Nav.ets` 的 takeAssignmentId/takeStudentId 传递。
   */
  @Builder
  private PageMap(name: string) {
    if (name === ROUTE_ASSIGNMENT_DETAIL) {
      AssignmentDetailPage()
    } else if (name === ROUTE_STUDENT_DETAIL) {
      StudentDetailPage()
    }
  }
}