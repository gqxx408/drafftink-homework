/**
 * 预警中心 —— 对应原型 pages/alerts.html。
 *
 * 设计意图：这是教师的「待办入口」。顶部按类别（提交/订正）与严重度给出总量，
 * 下面按筛选页签收窄到具体的人。语义色**只**表达严重度，不做装饰。
 */

import { Skeleton, Space } from '../common/Theme';
import { AlertItem, AlertFilter } from '../common/Models';
import { classId } from '../common/Session';
import { repo, filterAlerts, openAlertCount, ackedAlertCount } from '../common/Repo';
import { TopBar } from '../components/Chrome';
import { FilterTab } from '../components/Chips';
import { SummaryCard } from '../components/Stats';
import { AlertCard } from '../components/Cards';

/**
 * 预警中心内容 —— 已改为 Index 的 Tab 内容（不再独立 @Entry）。
 * 对应原型 pages/alerts.html。
 */
@Component
export struct AlertsPage {
  @State private all: AlertItem[] = [];
  @State private filter: AlertFilter = 'all';

  aboutToAppear() {
    this.all = repo().getAlerts(classId());
  }

  private view(): AlertItem[] {
    return filterAlerts(this.all, this.filter);
  }

  private countOf(f: AlertFilter): number {
    return filterAlerts(this.all, f).length;
  }

  private countSeverity(s: string): number {
    let n = 0;
    this.all.forEach((a: AlertItem) => {
      if (a.severity === s && a.status === 'Open') {
        n++;
      }
    });
    return n;
  }

  build() {
    Column() {
      TopBar({
        title: '预警中心',
        subtitle: `共 ${openAlertCount(this.all)} 条待处理`
      })

      Scroll() {
        Column({ space: Space.S4 }) {
          /* ── 按类别汇总 ── */
          Row({ space: Space.S3 }) {
            SummaryCard({
              label: '提交问题', value: `${this.countOf('missing')}`,
              subtext: '未交 / 补交'
            })
            SummaryCard({
              label: '订正问题', value: `${this.countOf('pending')}`,
              subtext: '待订 / 二订'
            })
          }
          .width('100%')

          /* ── 按严重度汇总（待处理口径） ── */
          Row({ space: Space.S3 }) {
            SummaryCard({
              label: '待处理', value: `${openAlertCount(this.all)}`,
              subtext: '全部', accent: 'accent'
            })
            SummaryCard({
              label: '🔴 紧急', value: `${this.countSeverity('High')}`,
              subtext: '', accent: 'urgent'
            })
            SummaryCard({
              label: '🟠 预警', value: `${this.countSeverity('Medium')}`,
              subtext: '', accent: 'warn'
            })
            SummaryCard({
              label: '已处理', value: `${ackedAlertCount(this.all)}`,
              subtext: '', accent: 'ok'
            })
          }
          .width('100%')

          /* ── 筛选页签 ── */
          Row({ space: Space.S2 }) {
            FilterTab({
              label: '全部', count: this.countOf('all'),
              active: this.filter === 'all', onTap: () => this.filter = 'all'
            })
            FilterTab({
              label: '提交问题', count: this.countOf('missing'),
              active: this.filter === 'missing', onTap: () => this.filter = 'missing'
            })
            FilterTab({
              label: '订正问题', count: this.countOf('pending'),
              active: this.filter === 'pending', onTap: () => this.filter = 'pending'
            })
            FilterTab({
              label: '成绩波动', count: this.countOf('fluctuate'),
              active: this.filter === 'fluctuate', onTap: () => this.filter = 'fluctuate'
            })
          }
          .width('100%')

          /* ── 预警卡列表 ── */
          Column({ space: Space.S3 }) {
            ForEach(this.view(), (a: AlertItem) => {
              AlertCard({ item: a })
            }, (a: AlertItem) => a.warningId)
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