/**
 * 统计类组件：区块标题、统计卡（含左侧语义色条）、汇总卡。
 * 对应原型 section / stat-card / summary-card。
 */

import {
  Skeleton, Space, Radius, TypeScale, Weight, Level
} from '../common/Theme';

/** 统计卡的左侧语义色条取色 */
export class Accent {
  static of(kind: string): string {
    switch (kind) {
      case 'ok':
        return Level.OK;
      case 'warn':
        return Level.WARN;
      case 'urgent':
        return Level.URGENT;
      case 'watch':
        return Level.WATCH;
      default:
        return Skeleton.TEXT_MUTED;
    }
  }
}

@Component
export struct SectionHeader {
  @Prop title: string = '';
  @Prop linkText: string = '';
  onLink?: () => void = undefined;

  build() {
    Row() {
      Text(this.title)
        .fontSize(TypeScale.TITLE_MD)
        .fontWeight(Weight.SEMIBOLD)
        .fontColor(Skeleton.TEXT_PRIMARY)
        .layoutWeight(1)
      if (this.linkText.length > 0) {
        Text(`${this.linkText} ›`)
          .fontSize(TypeScale.BODY_SM)
          .fontColor(Skeleton.ACCENT)
          .onClick(() => {
            if (this.onLink) {
              this.onLink();
            }
          })
      }
    }
    .width('100%')
    .margin({ bottom: Space.S3 })
  }
}

@Component
export struct StatCard {
  @Prop label: string = '';
  @Prop value: string = '';
  @Prop subtext: string = '';
  /** 左侧色条语义：ok / warn / urgent / watch / muted */
  @Prop accent: string = 'muted';
  /** 副文本里需要高亮的片段（如「未交 <b>4</b> 人」），传 null 则不高亮 */
  @Prop highlight: string = '';

  build() {
    Row() {
      // 左侧 3px 语义色条
      Row()
        .width(3)
        .height('100%')
        .backgroundColor(Accent.of(this.accent))
        .borderRadius(Radius.SM)
      Column({ space: Space.S1 }) {
        Text(this.label)
          .fontSize(TypeScale.BODY_SM)
          .fontColor(Skeleton.TEXT_MUTED)
        Text(this.value)
          .fontSize(TypeScale.DISPLAY_MD)
          .fontWeight(Weight.BOLD)
          .fontColor(Skeleton.TEXT_PRIMARY)
        if (this.subtext.length > 0) {
          if (this.highlight.length > 0 && this.subtext.indexOf(this.highlight) >= 0) {
            // 原型 subtext 里有一个需要着色的高亮片段（如「未交 4 人」里的 4）。
            // 拆成两段 Text 并排——比在字符串里塞富文本模板可靠
            // （{{c.x}} 只对 TextAttribute.text() 生效，Text(string) 不吃）。
            Row({ space: 2 }) {
              Text(this.subtext.substring(0, this.subtext.indexOf(this.highlight)))
                .fontSize(TypeScale.BODY_SM)
                .fontColor(Skeleton.TEXT_MUTED)
              Text(this.highlight)
                .fontSize(TypeScale.BODY_SM)
                .fontWeight(Weight.MEDIUM)
                .fontColor(Level.URGENT)
              Text(this.subtext.substring(this.subtext.indexOf(this.highlight) + this.highlight.length))
                .fontSize(TypeScale.BODY_SM)
                .fontColor(Skeleton.TEXT_MUTED)
            }
          } else {
            Text(this.subtext)
              .fontSize(TypeScale.BODY_SM)
              .fontColor(Skeleton.TEXT_MUTED)
          }
        }
      }
      .alignItems(HorizontalAlign.Start)
      .padding({ left: Space.S3, top: Space.S3, bottom: Space.S3 })
      .layoutWeight(1)
    }
    .width('100%')
    .backgroundColor(Skeleton.PANEL)
    .borderRadius(Radius.LG)
  }
}

@Component
export struct SummaryCard {
  @Prop label: string = '';
  @Prop value: string = '';
  @Prop subtext: string = '';
  @Prop accent: string = 'accent';

  build() {
    Column({ space: Space.S1 }) {
      Text(this.label)
        .fontSize(TypeScale.BODY_SM)
        .fontColor(Skeleton.TEXT_MUTED)
      Text(this.value)
        .fontSize(TypeScale.DISPLAY_MD)
        .fontWeight(Weight.BOLD)
        .fontColor(Skeleton.TEXT_PRIMARY)
      Text(this.subtext)
        .fontSize(TypeScale.BODY_SM)
        .fontColor(Skeleton.TEXT_MUTED)
    }
    .alignItems(HorizontalAlign.Start)
    .layoutWeight(1)
    .padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 })
    .backgroundColor(Skeleton.PANEL)
    .borderRadius(Radius.LG)
  }
}