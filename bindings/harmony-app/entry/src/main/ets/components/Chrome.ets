/**
 * 导航骨架：顶栏（标题/副标题/铃铛角标）与底部三 Tab 导航。
 * 对应原型的 top-bar / app-bar / bottom-nav。
 *
 * ⚠️ 已从 `@ohos.router` 迁到 `Navigation`/`NavPathStack`（API 12 弃用了 router 的
 * pushUrl/replaceUrl/getParams/back，ArkTS 会刷 WARN 且无法逐行抑制）：
 * - Tab 切换由父页面（`Index`）的 `@State tab` 驱动，本组件只回调，不自己跳路由
 * - 返回按钮调 `pathStack.pop()`
 */

import { Skeleton, Space, TypeScale, Weight, Radius, Level } from '../common/Theme';
import { TAB_DASHBOARD, TAB_ASSIGNMENTS, TAB_ALERTS } from '../common/Nav';

/** 底部 Tab 定义 */
// ⚠️ ArkTS 不支持构造函数的参数属性（`constructor(public x: T)`）
// ——必须显式声明字段再逐个赋值（arkts-no-ctor-prop-decls）。
export class NavTab {
  public key: string;
  public icon: string;
  public label: string;

  constructor(key: string, icon: string, label: string) {
    this.key = key;
    this.icon = icon;
    this.label = label;
  }
}

@Component
export struct TopBar {
  @Prop title: string = '';
  @Prop subtitle: string = '';
  /** 未处理预警数；>0 才显示铃铛与角标 */
  @Prop badge: number = 0;
  /** 显示返回箭头（详情页用） */
  @Prop showBack: boolean = false;
  onBack?: () => void = undefined;

  build() {
    Row() {
      if (this.showBack) {
        Text('←')
          .fontSize(TypeScale.TITLE_LG)
          .fontColor(Skeleton.TEXT_PRIMARY)
          .width(28)
          .onClick(() => {
            if (this.onBack) {
              this.onBack();
            }
            // 没有 onBack 时不做任何事——调用方应传 pathStack.pop()，
            // 这里不再自己 import router（已弃用）
          })
      } else {
        Blank().width(Space.S2)
      }

      Column({ space: 2 }) {
        Text(this.title)
          .fontSize(TypeScale.TITLE_LG)
          .fontWeight(Weight.SEMIBOLD)
          .fontColor(Skeleton.TEXT_PRIMARY)
        if (this.subtitle.length > 0) {
          Text(this.subtitle)
            .fontSize(TypeScale.BODY_SM)
            .fontColor(Skeleton.TEXT_MUTED)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)

      // ⚠️ Bell + 角标仅在首页出现（其余页无 badge）
      if (this.badge > 0) {
        Stack({ alignContent: Alignment.TopEnd }) {
          Text('🔔')
            .fontSize(TypeScale.TITLE_LG)
          Text(`${this.badge}`)
            .fontSize(TypeScale.LABEL_SM)
            .fontColor('#ffffff')
            .backgroundColor(Level.URGENT)
            .borderRadius(Radius.FULL)
            .padding({ left: 5, right: 5, top: 1, bottom: 1 })
            .margin({ left: -10, top: -4 })
        }
      }
    }
    .width('100%')
    .padding({ left: Space.S4, right: Space.S4, top: Space.S4, bottom: Space.S3 })
    .backgroundColor(Skeleton.BG)
  }
}

@Component
export struct BottomNav {
  /** 当前激活的 Tab key */
  @Prop active: string = TAB_DASHBOARD;
  /** Tab 列表（由 Index 提供，避免本组件再写死一份） */
  @Prop tabs: NavTab[] = [
    new NavTab(TAB_DASHBOARD, '📊', '概览'),
    new NavTab(TAB_ASSIGNMENTS, '📝', '作业'),
    new NavTab(TAB_ALERTS, '⚠️', '预警')
  ];
  /** 选中回调：由父页面切 @State tab，**本组件不跳路由** */
  onSelect?: (key: string) => void = undefined;

  build() {
    Row() {
      ForEach(this.tabs, (tab: NavTab) => {
        Column({ space: 2 }) {
          Text(tab.icon).fontSize(TypeScale.TITLE_MD)
          Text(tab.label).fontSize(TypeScale.LABEL_SM)
        }
        .layoutWeight(1)
        .padding({ top: Space.S2, bottom: Space.S3 })
        .alignItems(HorizontalAlign.Center)
        .onClick(() => {
          if (this.onSelect) {
            this.onSelect(tab.key);
          }
        })
        // 当前 Tab 不透明，其余半透明（原型行为）
        .opacity(tab.key === this.active ? 1.0 : 0.55)
      }, (tab: NavTab) => tab.key)
    }
    .width('100%')
    .backgroundColor(Skeleton.PANEL)
    .border({ width: { top: 1 }, color: Skeleton.BORDER })
  }
}