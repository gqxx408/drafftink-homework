/**
 * 卡片类组件：需要关注学生卡、预警卡、作业卡。
 * 对应原型 student-card / alert-card / assignment-card。
 */

import {
  Skeleton, Space, Radius, TypeScale, Weight, Level,
  levelColor, levelLabel, correctionColor, levelDot
} from '../common/Theme';
import { AlertItem, AssignmentSummary, Severity, emptyAlertItem, emptyAssignmentSummary } from '../common/Models';
import { Tag, ProgressRow, SeverityBadge } from './Chips';
import router from '@ohos.router';
import { pushStudentDetail, pushAssignmentDetail } from '../common/Nav';

/* ─────────────────── 首页「需要关注」学生卡 ─────────────────── */

@Component
export struct StudentCard {
  @Consume('pathStack') pathStack: NavPathStack;
  @Prop studentId: number = 0;
  @Prop name: string = '';
  @Prop studentNumber: string = '';
  @Prop reason: string = '';
  @Prop severity: Severity = 'Medium';

  build() {
    Row({ space: Space.S3 }) {
      Row()
        .width(3)
        .height(36)
        .backgroundColor(levelColor(this.severity))
        .borderRadius(Radius.SM)
      Column({ space: Space.S1 }) {
        Row({ space: Space.S2 }) {
          Text(this.name)
            .fontSize(TypeScale.TITLE_SM)
            .fontWeight(Weight.MEDIUM)
            .fontColor(Skeleton.TEXT_PRIMARY)
          Text(this.studentNumber)
            .fontSize(TypeScale.BODY_SM)
            .fontColor(Skeleton.TEXT_MUTED)
        }
        Text(this.reason)
          .fontSize(TypeScale.BODY_SM)
          .fontColor(Skeleton.TEXT_MUTED)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      Text('›')
        .fontSize(TypeScale.TITLE_MD)
        .fontColor(Skeleton.TEXT_MUTED)
    }
    .width('100%')
    .padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 })
    .backgroundColor(Skeleton.PANEL)
    .borderRadius(Radius.LG)
    .onClick(() => {
      pushStudentDetail(this.pathStack, this.studentId);
    })
  }
}

/* ─────────────────── 预警中心预警卡 ─────────────────── */

@Component
export struct AlertCard {
  @Consume('pathStack') pathStack: NavPathStack;
  @Prop item: AlertItem = emptyAlertItem();

  build() {
    Column({ space: Space.S3 }) {
      // ── 顶行：学生 + 严重度 ──
      Row({ space: Space.S2 }) {
        Text(this.item.studentName)
          .fontSize(TypeScale.TITLE_SM)
          .fontWeight(Weight.MEDIUM)
          .fontColor(Skeleton.TEXT_PRIMARY)
        Text(this.item.studentNumber)
          .fontSize(TypeScale.BODY_SM)
          .fontColor(Skeleton.TEXT_MUTED)
          .layoutWeight(1)
        SeverityBadge({ severity: this.item.severity })
      }
      .width('100%')

      // ── 原因 ──
      Text(this.item.reason)
        .fontSize(TypeScale.BODY_MD)
        .fontColor(Skeleton.TEXT_PRIMARY)
        .width('100%')

      // ── 类别标签（🔴 缺交预警 等） ──
      Row({ space: Space.S2 }) {
        Text(`${levelDotOf(this.item.severity)} ${this.item.category}`)
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(levelColor(this.item.severity))
      }

      // ── 底行：学科 · 类型 · 时间 ──
      Row({ space: Space.S2 }) {
        Tag({ text: this.item.subject })
        Text(`· ${this.item.examType}`)
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(Skeleton.TEXT_MUTED)
        Blank().layoutWeight(1)
        Text(this.item.createdAt)
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .width('100%')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: Space.S4, right: Space.S4, top: Space.S4, bottom: Space.S4 })
    .backgroundColor(Skeleton.PANEL)
    .borderRadius(Radius.LG)
    .onClick(() => {
      pushStudentDetail(this.pathStack, this.item.studentId);
    })
  }
}

function levelDotOf(sev: Severity): string {
  if (sev === 'High') {
    return '🔴';
  }
  if (sev === 'Medium') {
    return '🟠';
  }
  return '🟡';
}

/* ─────────────────── 作业列表作业卡 ─────────────────── */

@Component
export struct AssignmentCard {
  @Consume('pathStack') pathStack: NavPathStack;
  @Prop data: AssignmentSummary = emptyAssignmentSummary();

  build() {
    Column({ space: Space.S3 }) {
      // ── 卡头：标题 + 学科标签 + 箭头 ──
      Row({ space: Space.S2 }) {
        Text(this.data.title)
          .fontSize(TypeScale.TITLE_SM)
          .fontWeight(Weight.MEDIUM)
          .fontColor(Skeleton.TEXT_PRIMARY)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        Tag({ text: this.data.subject, color: Skeleton.ACCENT })
        Text('›')
          .fontSize(TypeScale.TITLE_MD)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .width('100%')

      // ── 元信息：日期 · 类型 ──
      Row({ space: Space.S2 }) {
        Text(this.data.date)
          .fontSize(TypeScale.BODY_SM)
          .fontColor(Skeleton.TEXT_MUTED)
        Text(`· ${this.data.examType}`)
          .fontSize(TypeScale.BODY_SM)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .width('100%')

      // ── 提交进度 ──
      ProgressRow({
        label: '提交',
        done: this.data.submitted,
        total: this.data.totalStudents,
        color: this.data.missing > 0 ? Level.OK : Level.OK
      })

      // ── 订正进度 + 分段条 ──
      Row({ space: Space.S2 }) {
        Text('订正')
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(Skeleton.TEXT_MUTED)
        // 订正三段：已订正 / 待订正 / 二次订正
        Row() {
          Segment({ count: this.data.correctionDone, color: correctionColor('已订正') })
          Segment({ count: this.data.correctionPending, color: correctionColor('待订正') })
          Segment({ count: this.data.correctionRe, color: correctionColor('二次订正') })
        }
        .height(4)
        .layoutWeight(1)
        .borderRadius(Radius.FULL)
        .clip(true)
        Blank().width(Space.S2)
        Text(`${this.data.correctionDone}/${this.data.submitted}`)
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .width('100%')

      // ── 订正待办提示（有待订正/二次订正才显示） ──
      if (this.data.correctionPending > 0 || this.data.correctionRe > 0) {
        Row({ space: Space.S2 }) {
          if (this.data.correctionPending > 0) {
            Text(`待${this.data.correctionPending}`)
              .fontSize(TypeScale.LABEL_SM)
              .fontColor(correctionColor('待订正'))
          }
          if (this.data.correctionRe > 0) {
            Text(`· 二订${this.data.correctionRe}`)
              .fontSize(TypeScale.LABEL_SM)
              .fontColor(correctionColor('二次订正'))
          }
        }
        .width('100%')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: Space.S4, right: Space.S4, top: Space.S4, bottom: Space.S4 })
    .backgroundColor(Skeleton.PANEL)
    .borderRadius(Radius.LG)
    .onClick(() => {
      pushAssignmentDetail(this.pathStack, this.data.id);
    })
  }
}

/** 订正分段条的一格 */
@Component
struct Segment {
  @Prop count: number = 0;
  @Prop color: string = Skeleton.BORDER;

  build() {
    if (this.count > 0) {
      Row().layoutWeight(this.count).height('100%').backgroundColor(this.color)
    } else {
      Row().layoutWeight(0.0001).height('100%')
    }
  }
}