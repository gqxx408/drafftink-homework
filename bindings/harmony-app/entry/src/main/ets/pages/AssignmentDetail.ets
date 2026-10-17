/**
 * 作业详情 —— 对应原型 pages/assignment-detail.html。
 *
 * 设计意图：这次作业交得怎么样（提交/订正两率）+ 谁没交/没订（学生明细），
 * 两页签切换；未交行带严重度色条，点行进学生详情。
 */

import { Skeleton, Space } from '../common/Theme';
import { classId } from '../common/Session';
import { takeAssignmentId, popPage } from '../common/Nav';
import { AssignmentSummary, SubmissionDetail, emptyAssignmentSummary } from '../common/Models';
import { repo, ratio } from '../common/Repo';
import { TopBar } from '../components/Chrome';
import { FilterTab, Tag } from '../components/Chips';
import { SummaryCard } from '../components/Stats';
import { StudentRow } from '../components/Rows';

/**
 * 作业详情 —— 已改为 navDestination 页面（由 Index 的 PageMap 注册）。
 *
 * ⚠️ 必须包在 `NavDestination` 里（子页面根组件的要求）。
 * 入参不走 `onReady(ctx)`——那个 `param` 是 `Object` 类型，会被 ArkTS 的
 * `arkts-no-any-unknown` 拦下；改用 `Nav.ets` 的 `takeAssignmentId()`。
 */
@Component
export struct AssignmentDetailPage {
  @Consume('pathStack') pathStack: NavPathStack;
  @State private assignmentId: number = 1;
  @State private classId: number = 1;
  @State private data: AssignmentSummary = emptyAssignmentSummary();
  @State private subs: SubmissionDetail[] = [];
  @State private tab: string = 'submit'; // submit | correction

  aboutToAppear() {
    // classId 取会话态（首启建班时已写入），不再从路由参数猜
    this.classId = classId();
    // 入参由 pushAssignmentDetail 存到模块级，这里取走即清空
    this.assignmentId = takeAssignmentId(this.assignmentId);
    const r = repo();
    this.data = r.getAssignments(this.classId)
      .filter((a: AssignmentSummary) => a.id === this.assignmentId)[0];
    this.subs = r.getSubmissions(this.classId, this.assignmentId);
  }

  /** 当前页签下要显示的学生行（提交：全部；订正：未订正的） */
  private view(): SubmissionDetail[] {
    if (this.tab === 'submit') {
      return this.subs;
    }
    return this.subs.filter((s: SubmissionDetail) => s.correctionStatus !== '已订正');
  }

  private submitRate(): number {
    return Math.round(ratio(this.data.submitted, this.data.totalStudents) * 100);
  }

  private correctionRate(): number {
    return Math.round(ratio(this.data.correctionDone, this.data.submitted) * 100);
  }

  private correctionPendingCount(): number {
    let n = 0;
    this.subs.forEach((s: SubmissionDetail) => {
      if (s.correctionStatus !== '已订正' && s.correctionStatus !== '无需订正') {
        n++;
      }
    });
    return n;
  }

  build() {
    NavDestination() {
      Column() {
        TopBar({
          title: '作业详情',
          showBack: true,
          onBack: () => popPage(this.pathStack)
        })

      Scroll() {
        Column({ space: Space.S4 }) {
          /* ── 标题区 ── */
          Column({ space: Space.S2 }) {
            Row({ space: Space.S2 }) {
              Text(this.data.title)
                .fontSize(20)
                .fontWeight(600)
                .fontColor(Skeleton.TEXT_PRIMARY)
                .maxLines(2)
              Tag({ text: this.data.subject, color: Skeleton.ACCENT })
            }
            Text(`${this.data.date} · ${this.data.examType}`)
              .fontSize(14)
              .fontColor(Skeleton.TEXT_MUTED)
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')

          /* ── 提交率 / 订正率 ── */
          Row({ space: Space.S3 }) {
            SummaryCard({
              label: '提交率', value: `${this.submitRate()}%`,
              subtext: `${this.data.submitted}/${this.data.totalStudents}`
            })
            SummaryCard({
              label: '订正率', value: `${this.correctionRate()}%`,
              subtext: `${this.data.correctionDone}/${this.data.submitted}`
            })
          }
          .width('100%')

          /* ── 页签 ── */
          Row({ space: Space.S2 }) {
            FilterTab({
              label: '提交情况', count: this.data.submitted,
              active: this.tab === 'submit',
              onTap: () => this.tab = 'submit'
            })
            FilterTab({
              label: '订正情况', count: this.correctionPendingCount(),
              active: this.tab === 'correction',
              onTap: () => this.tab = 'correction'
            })
            Blank().layoutWeight(1)
          }
          .width('100%')

          /* ── 学生行列表 ── */
          Column() {
            ForEach(this.view(), (s: SubmissionDetail) => {
              StudentRow({ data: s })
            }, (s: SubmissionDetail) => `${s.studentId}`)
          }
          .width('100%')
        }
        .width('100%')
        .padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 })
      }
      .layoutWeight(1)
      .scrollBar(BarState.Off)
      .backgroundColor(Skeleton.BG)
      }
    }
    .title('作业详情')
  }
}