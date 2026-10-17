/**
 * 图表类组件：本周提交率柱状图、订正概览分段条。
 * 对应原型 bar-chart / segmented-bar / correction-legend。
 *
 * 纯 ArkUI 布局实现（不引三方图表库），保证离线可构建、体积为零。
 */

import {
  Skeleton, Space, Radius, TypeScale, Weight, Level
} from '../common/Theme';
import { DayRate, CorrectionSlice } from '../common/Models';

/** 提交率 → 柱色（≥90 绿 / ≥85 黄 / 其余红） */
function rateColor(rate: number): string {
  if (rate >= 90) {
    return Level.OK;
  }
  if (rate >= 85) {
    return Level.WARN;
  }
  return Level.URGENT;
}

/** 柱图区最大高度（vp），柱子按百分比缩放，避免超出容器 */
const CHART_MAX_H: number = 120;
const CHART_MIN_H: number = 12;

@Component
export struct BarChart {
  @Prop data: DayRate[] = [];

  build() {
    Row() {
      ForEach(this.data, (d: DayRate) => {
        Column({ space: Space.S2 }) {
          // 柱顶数值
          Text(`${d.rate}%`)
            .fontSize(TypeScale.LABEL_SM)
            .fontColor(Skeleton.TEXT_MUTED)
          // 柱体：高度 = 比例 * CHART_MAX_H
          Row()
            .width(28)
            .height(Math.max(CHART_MIN_H, CHART_MAX_H * d.rate / 100))
            .backgroundColor(rateColor(d.rate))
            .borderRadius({ topLeft: Radius.SM, topRight: Radius.SM })
          // 星期标签
          Text(d.day)
            .fontSize(TypeScale.LABEL_SM)
            .fontColor(Skeleton.TEXT_MUTED)
        }
        .alignItems(HorizontalAlign.Center)
        .layoutWeight(1)
      }, (d: DayRate) => d.day)
    }
    .width('100%')
    .justifyContent(FlexAlign.SpaceAround)
    .alignItems(VerticalAlign.Bottom)
    .padding({ top: Space.S3, bottom: Space.S3 })
    .backgroundColor(Skeleton.PANEL)
    .borderRadius(Radius.LG)
  }
}

@Component
export struct CorrectionBars {
  @Prop slices: CorrectionSlice[] = [];

  /** 总量（切片 count 之和） */
  private total(): number {
    let t = 0;
    this.slices.forEach((s: CorrectionSlice) => { t += s.count; });
    return t;
  }

  build() {
    Column({ space: Space.S3 }) {
      // ── 分段条 ──
      Row() {
        ForEach(this.slices, (s: CorrectionSlice) => {
          if (this.total() > 0 && s.count > 0) {
            Row()
              .height(8)
              .layoutWeight(s.count)
              .backgroundColor(s.color)
          }
        }, (s: CorrectionSlice) => s.label)
      }
      .width('100%')
      .borderRadius(Radius.FULL)
      .clip(true)

      // ── 图例：色点 + 标签 + 计数 ──
      Row() {
        ForEach(this.slices, (s: CorrectionSlice) => {
          Row({ space: Space.S2 }) {
            Row()
              .width(8)
              .height(8)
              .backgroundColor(s.color)
              .borderRadius(Radius.FULL)
            Text(s.label)
              .fontSize(TypeScale.BODY_SM)
              .fontColor(Skeleton.TEXT_MUTED)
            Text(`${s.count}人`)
              .fontSize(TypeScale.BODY_SM)
              .fontWeight(Weight.MEDIUM)
              .fontColor(Skeleton.TEXT_PRIMARY)
          }
          .layoutWeight(1)
        }, (s: CorrectionSlice) => s.label)
      }
      .width('100%')
    }
    .width('100%')
    .padding({ top: Space.S3, bottom: Space.S3, left: Space.S4, right: Space.S4 })
    .backgroundColor(Skeleton.PANEL)
    .borderRadius(Radius.LG)
  }
}

/**
 * 小圆点（图例 / 严重度指示通用）。
 *
 * ⚠️ 属性名**不能叫 `size`**：那会覆盖 ArkUI `CustomComponent` 的内置
 * `.size(value: SizeOptions)` 方法，编译期直接报类型不兼容。
 */
@Component
export struct Dot {
  @Prop dotSize: number = 8;
  @Prop color: string = Skeleton.TEXT_MUTED;

  build() {
    Row()
      .width(this.dotSize)
      .height(this.dotSize)
      .backgroundColor(this.color)
      .borderRadius(Radius.FULL)
  }
}