/**
 * 标签与徽章类组件：学科标签、状态徽章（提交/订正）、严重度徽章、筛选页签。
 * 对应原型 subject-tag / status-badge / badge-* / severity-badge / filter-tab / filter-chip / pill。
 *
 * ⚠️ 语义色一律经 Theme 的映射函数取，**禁止**在此写裸色值。
 */

import {
  Skeleton, Space, Radius, TypeScale, Weight, Level,
  submitColor, correctionColor, levelColor, levelLabel
} from '../common/Theme';

/** 描边式小标签（学科等） */
@Component
export struct Tag {
  @Prop text: string = '';
  @Prop color: string = Skeleton.TEXT_MUTED;

  build() {
    Text(this.text)
      .fontSize(TypeScale.LABEL_SM)
      .fontColor(this.color)
      .padding({ left: Space.S2, right: Space.S2, top: 2, bottom: 2 })
      .borderRadius(Radius.SM)
      .border({ width: 1, color: this.color })
  }
}

/** 实心态小徽章（状态用） */
@Component
export struct StatusBadge {
  @Prop text: string = '';
  /** 'submit' 走提交状态色表；'correction' 走订正状态色表 */
  @Prop kind: string = 'submit';

  private color(): string {
    return this.kind === 'correction'
      ? correctionColor(this.text)
      : submitColor(this.text);
  }

  build() {
    Text(this.text)
      .fontSize(TypeScale.LABEL_SM)
      .fontWeight(Weight.MEDIUM)
      .fontColor(this.color())
      .padding({ left: Space.S2, right: Space.S2, top: 2, bottom: 2 })
      .borderRadius(Radius.SM)
      .backgroundColor(this.color() + '22') // 22 = 13% 透明度的十六进制后缀
  }
}

/** 严重度徽章：色点 + 文案（如「紧急」） */
@Component
export struct SeverityBadge {
  @Prop severity: string = '';

  build() {
    Row({ space: Space.S1 }) {
      Row()
        .width(6)
        .height(6)
        .backgroundColor(levelColor(this.severity))
        .borderRadius(Radius.FULL)
      Text(levelLabel(this.severity))
        .fontSize(TypeScale.LABEL_SM)
        .fontWeight(Weight.MEDIUM)
        .fontColor(levelColor(this.severity))
    }
    .padding({ left: Space.S2, right: Space.S2, top: 3, bottom: 3 })
    .borderRadius(Radius.SM)
    .backgroundColor(levelColor(this.severity) + '22')
  }
}

/** 提交进度条 + 「40/42」计数行 */
@Component
export struct ProgressRow {
  @Prop label: string = '';
  @Prop done: number = 0;
  @Prop total: number = 0;
  @Prop color: string = Level.OK;

  build() {
    Row({ space: Space.S2 }) {
      Text(this.label)
        .fontSize(TypeScale.LABEL_SM)
        .fontColor(Skeleton.TEXT_MUTED)
      // 轨道 + 填充
      Row() {
        Row()
          .height(4)
          .width(this.total > 0 ? `${this.done * 100 / this.total}%` : '0%')
          .backgroundColor(this.color)
          .borderRadius(Radius.FULL)
      }
      .height(4)
      .layoutWeight(1)
      .backgroundColor(Skeleton.BORDER)
      .borderRadius(Radius.FULL)
      // 等宽数字，避免数字跳动
      Text(`${this.done}/${this.total}`)
        .fontSize(TypeScale.LABEL_SM)
        .fontColor(Skeleton.TEXT_MUTED)
    }
    .width('100%')
  }
}

/** 通用筛选页签（横向滚动的胶囊按钮） */
@Component
export struct FilterTab {
  @Prop label: string = '';
  @Prop count: number = 0;
  @Prop active: boolean = false;
  onTap?: () => void = undefined;

  build() {
    Row({ space: Space.S1 }) {
      Text(this.label)
        .fontSize(TypeScale.BODY_SM)
        .fontColor(this.active ? '#ffffff' : Skeleton.TEXT_MUTED)
      if (this.count > 0) {
        Text(`${this.count}`)
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(this.active ? '#ffffff' : Skeleton.TEXT_MUTED)
      }
    }
    .padding({ left: Space.S3, right: Space.S3, top: Space.S2, bottom: Space.S2 })
    .borderRadius(Radius.FULL)
    .backgroundColor(this.active ? Skeleton.ACCENT : Skeleton.PANEL_2)
    .onClick(() => {
      if (this.onTap) {
        this.onTap();
      }
    })
  }
}