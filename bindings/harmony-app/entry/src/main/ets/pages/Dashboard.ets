/**
 * 首页概览 —— 对应原型 pages/dashboard.html。
 *
 * 信息层级（自上而下）：班级身份 → 今日作业 → 订正追踪 → 本周提交率 → 订正概览 → 需要关注。
 * 设计意图：教师 3 秒内回答「今天怎么样 / 谁要盯」。
 */

import { Skeleton, Space } from '../common/Theme';
import { ClassOverview, AlertItem, emptyClassOverview } from '../common/Models';
import { classId } from '../common/Session';
import { repo, openAlertCount } from '../common/Repo';
import { TopBar } from '../components/Chrome';
import { SectionHeader, StatCard } from '../components/Stats';
import { BarChart, CorrectionBars } from '../components/Charts';
import { StudentCard } from '../components/Cards';

/**
 * 首页概览内容 —— 已改为 Index 的 Tab 内容（不再独立 @Entry）。
 * 对应原型 pages/dashboard.html。
 */
@Component
export struct DashboardPage {
  /** 「今日作业 → 查看全部」：切到作业 Tab（由 Index 处理） */
  onOpenAssignments?: () => void = undefined;
  @State private overview: ClassOverview = emptyClassOverview();
  @State private attention: AlertItem[] = [];

  aboutToAppear() {
    const r = repo();
    this.overview = r.getOverview(classId());
    // 「需要关注」= 未处理（Open）预警，按严重度降序
    this.attention = r.getAlerts(classId())
      .filter((a: AlertItem) => a.status === 'Open')
      .sort((a: AlertItem, b: AlertItem) => this.rank(a.severity) - this.rank(b.severity));
  }

  private rank(s: string): number {
    return s === 'High' ? 0 : (s === 'Medium' ? 1 : 2);
  }

  build() {
    Column() {
      TopBar({
        title: this.overview.className,
        subtitle: `共${this.overview.studentCount}名学生 · 今日概览`,
        badge: openAlertCount(repo().getAlerts(classId()))
      })

      Scroll() {
        Column({ space: Space.S6 }) {
          /* ── 今日作业 ── */
          Column() {
            SectionHeader({
              title: '今日作业',
              linkText: '查看全部',
              onLink: () => {
                if (this.onOpenAssignments) {
                  this.onOpenAssignments();
                }
              }
            })
            Row({ space: Space.S3 }) {
              StatCard({
                label: '作业次数',
                value: `${this.overview.todayAssignmentCount}`,
                subtext: `${this.overview.todayAssignmentCount}门学科`,
                accent: 'muted'
              })
              StatCard({
                label: '已交',
                value: `${this.overview.todaySubmitted}`,
                subtext: `未交 ${this.overview.todayMissing} 人`,
                accent: 'ok',
                highlight: `${this.overview.todayMissing}`
              })
            }
          }
          .width('100%')

          /* ── 订正追踪 ── */
          Column() {
            SectionHeader({ title: '订正追踪' })
            Row({ space: Space.S3 }) {
              StatCard({
                label: '待订正',
                value: `${this.overview.pendingCorrection}`,
                subtext: '',
                accent: 'warn'
              })
              StatCard({
                label: '二次订正',
                value: `${this.overview.reCorrection}`,
                subtext: '需重点关注',
                accent: 'urgent'
              })
            }
          }
          .width('100%')

          /* ── 本周提交率 ── */
          Column() {
            SectionHeader({ title: '本周提交率' })
            BarChart({ data: repo().getWeekRates(classId()) })
          }
          .width('100%')

          /* ── 订正概览 ── */
          Column() {
            SectionHeader({ title: '订正概览' })
            CorrectionBars({ slices: repo().getCorrectionSlices(classId()) })
          }
          .width('100%')

          /* ── 需要关注 ── */
          Column() {
            SectionHeader({ title: '需要关注' })
            Column({ space: Space.S3 }) {
              ForEach(this.attention, (a: AlertItem) => {
                StudentCard({
                  studentId: a.studentId,
                  name: a.studentName,
                  studentNumber: a.studentNumber,
                  reason: a.reason,
                  severity: a.severity
                })
              }, (a: AlertItem) => a.warningId)
            }
            .width('100%')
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