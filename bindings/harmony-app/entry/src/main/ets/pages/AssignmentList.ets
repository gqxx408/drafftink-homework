/**
 * 作业列表 —— 对应原型 pages/assignment-list.html。
 *
 * 设计意图：一眼看清「哪几次作业没交干净 / 订正欠了多少」，用筛选页签快速收窄。
 */

import { Skeleton, Space } from '../common/Theme';
import { AssignmentSummary, AssignmentFilter } from '../common/Models';
import { classId } from '../common/Session';
import { repo, filterAssignments, ratio } from '../common/Repo';
import { TopBar } from '../components/Chrome';
import { FilterTab } from '../components/Chips';
import { AssignmentCard } from '../components/Cards';
import { SummaryCard } from '../components/Stats';

/**
 * 作业列表内容 —— 已改为 Index 的 Tab 内容（不再独立 @Entry）。
 * 对应原型 pages/assignment-list.html。
 */
@Component
export struct AssignmentListPage {
  @State private all: AssignmentSummary[] = [];
  @State private filter: AssignmentFilter = 'all';

  aboutToAppear() {
    this.all = repo().getAssignments(classId());
  }

  private view(): AssignmentSummary[] {
    return filterAssignments(this.all, this.filter);
  }

  /** 汇总三数：提交率 / 订正率 / 未交人次 */
  private submitRate(): number {
    let s = 0;
    let t = 0;
    this.all.forEach((a: AssignmentSummary) => {
      s += a.submitted;
      t += a.totalStudents;
    });
    return Math.round(ratio(s, t) * 100);
  }

  private correctionRate(): number {
    let d = 0;
    let t = 0;
    this.all.forEach((a: AssignmentSummary) => {
      d += a.correctionDone;
      t += a.submitted;
    });
    return Math.round(ratio(d, t) * 100);
  }

  private missingTotal(): number {
    let m = 0;
    this.all.forEach((a: AssignmentSummary) => { m += a.missing; });
    return m;
  }

  private countOf(f: AssignmentFilter): number {
    return filterAssignments(this.all, f).length;
  }

  build() {
    Column() {
      TopBar({
        title: '作业列表',
        subtitle: `共 ${this.all.length} 次作业`,
        showBack: true
      })

      Scroll() {
        Column({ space: Space.S4 }) {
          /* ── 汇总三卡 ── */
          Row({ space: Space.S3 }) {
            SummaryCard({
              label: '提交率', value: `${this.submitRate()}%`,
              subtext: '近两周', accent: 'ok'
            })
            SummaryCard({
              label: '订正率', value: `${this.correctionRate()}%`,
              subtext: '已订正/已交', accent: 'warn'
            })
            SummaryCard({
              label: '未交', value: `${this.missingTotal()}`,
              subtext: '人次', accent: 'urgent'
            })
          }
          .width('100%')

          /* ── 筛选页签 ── */
          Row({ space: Space.S2 }) {
            FilterTab({
              label: '全部', count: this.countOf('all'),
              active: this.filter === 'all',
              onTap: () => this.filter = 'all'
            })
            FilterTab({
              label: '有未交', count: this.countOf('missing'),
              active: this.filter === 'missing',
              onTap: () => this.filter = 'missing'
            })
            FilterTab({
              label: '待订正', count: this.countOf('pending'),
              active: this.filter === 'pending',
              onTap: () => this.filter = 'pending'
            })
            FilterTab({
              label: '二次订正', count: this.countOf('re'),
              active: this.filter === 're',
              onTap: () => this.filter = 're'
            })
          }
          .width('100%')

          /* ── 作业卡列表 ── */
          Column({ space: Space.S3 }) {
            ForEach(this.view(), (a: AssignmentSummary) => {
              AssignmentCard({ data: a })
            }, (a: AssignmentSummary) => `${a.id}`)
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
    .width('100%')
    .height('100%')
    .backgroundColor(Skeleton.BG)
  }
}