/**
 * 行式组件：作业详情的学生行、学生详情的作业时间轴。
 * 对应原型 student-row / severity-bar / timeline-item。
 */

import {
  Skeleton, Space, Radius, TypeScale, Weight,
  levelColor, correctionColor
} from '../common/Theme';
import { SubmissionDetail, StudentRecord, emptySubmissionDetail, emptyStudentRecord } from '../common/Models';
import { StatusBadge } from './Chips';
import router from '@ohos.router';
import { pushStudentDetail } from '../common/Nav';

/* ─────────────────── 作业详情：学生提交行 ─────────────────── */

@Component
export struct StudentRow {
  @Consume('pathStack') pathStack: NavPathStack;
  @Prop data: SubmissionDetail = emptySubmissionDetail();

  build() {
    Row({ space: Space.S3 }) {
      // 左侧严重度色条：无预警时不渲染（宽度 0）
      Row()
        .width(this.data.topSeverity ? 3 : 0)
        .height(32)
        .backgroundColor(this.data.topSeverity ? levelColor(this.data.topSeverity) : 'transparent')
        .borderRadius(Radius.SM)

      // 姓名 + 学号
      Column({ space: 2 }) {
        Text(this.data.studentName)
          .fontSize(TypeScale.BODY_MD)
          .fontColor(Skeleton.TEXT_PRIMARY)
        Text(this.data.studentNumber)
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .alignItems(HorizontalAlign.Start)
      .width(72)

      // 分数（未录用 '—'）
      Text(this.data.score)
        .fontSize(TypeScale.TITLE_SM)
        .fontWeight(Weight.MEDIUM)
        .fontColor(this.data.score === '—' ? Skeleton.TEXT_MUTED : Skeleton.TEXT_PRIMARY)
        .width(40)
        .textAlign(TextAlign.End)

      Blank().layoutWeight(1)

      // 提交 + 订正 两个状态徽章
      Row({ space: Space.S2 }) {
        StatusBadge({ text: this.data.status, kind: 'submit' })
        StatusBadge({ text: this.data.correctionStatus, kind: 'correction' })
      }
    }
    .width('100%')
    .padding({ top: Space.S3, bottom: Space.S3 })
    .onClick(() => {
      pushStudentDetail(this.pathStack, this.data.studentId);
    })
  }
}

/* ─────────────────── 学生详情：作业历史时间轴 ─────────────────── */

@Component
export struct TimelineItem {
  @Prop data: StudentRecord = emptyStudentRecord();
  /** 是否为最后一项（隐藏连接线） */
  @Prop isLast: boolean = false;

  build() {
    Row({ space: Space.S3 }) {
      // ── 左列：日期 + 学科 ──
      Column({ space: 2 }) {
        Text(this.data.date)
          .fontSize(TypeScale.LABEL_MD)
          .fontColor(Skeleton.TEXT_MUTED)
        Text(this.data.subject)
          .fontSize(TypeScale.LABEL_SM)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .alignItems(HorizontalAlign.End)
      .width(48)

      // ── 连接线 + 圆点 ──
      Column({ space: 0 }) {
        Row()
          .width(1)
          .height(Space.S2)
          .backgroundColor(Skeleton.BORDER)
        Row()
          .width(7)
          .height(7)
          .backgroundColor(dotColor(this.data.status))
          .borderRadius(Radius.FULL)
        if (!this.isLast) {
          Row()
            .width(1)
            .layoutWeight(1)
            .backgroundColor(Skeleton.BORDER)
        }
      }
      .width(8)

      // ── 右列：标题 + 状态 + 分数 ──
      Row({ space: Space.S2 }) {
        Column({ space: Space.S1 }) {
          Text(this.data.title)
            .fontSize(TypeScale.BODY_MD)
            .fontColor(Skeleton.TEXT_PRIMARY)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
          StatusBadge({ text: this.data.status, kind: 'submit' })
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)

        // 分数右对齐；未交不显示分数
        if (this.data.status !== '未交') {
          Text(this.data.score)
            .fontSize(TypeScale.TITLE_SM)
            .fontWeight(Weight.MEDIUM)
            .fontColor(Skeleton.TEXT_PRIMARY)
        }
      }
      .alignItems(VerticalAlign.Center)
      .layoutWeight(1)
      .padding({ bottom: Space.S4 })
    }
    .width('100%')
    .alignItems(VerticalAlign.Top)
  }
}

/** 时间轴圆点色：未交红 / 补交黄 / 其余绿 */
function dotColor(status: string): string {
  if (status === '未交') {
    return correctionColor('二次订正'); // 红
  }
  if (status === '补交') {
    return correctionColor('待订正');   // 黄
  }
  return correctionColor('已订正');      // 绿
}