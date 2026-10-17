/**
 * 学生详情 —— 对应原型 pages/student-detail.html。
 *
 * 设计意图：这个学生怎么了（预警 + 三项统计）→ 现在欠什么（订正追踪）→
 * 历史上怎么走的（时间轴）。时间轴按日期倒序，是全页的核心叙事线。
 */

import { Skeleton, Space, Radius, TypeScale, Weight, Level } from '../common/Theme';
import { StudentDetail, StudentRecord, PendingItem } from '../common/Models';
import { repo } from '../common/Repo';
import { classId } from '../common/Session';
import { takeStudentId, popPage } from '../common/Nav';
import { TopBar } from '../components/Chrome';
import { SectionHeader, StatCard } from '../components/Stats';
import { SeverityBadge } from '../components/Chips';
import { TimelineItem } from '../components/Rows';

/**
 * 空学生详情（占位）。
 *
 * ⚠️ 不能用 `{} as StudentDetail`：ArkTS 禁结构类型化（arkts-no-structural-typing），
 * 也禁无类型对象字面量。必须给一个**逐字段**满足接口的真对象。
 */
function emptyStudentDetail(): StudentDetail {
  return {
    studentId: 0,
    studentNumber: '',
    name: '',
    severity: null,
    stat: {
      assignmentCount: 0,
      submitted: 0,
      submittedRate: 0,
      correctionDone: 0,
      correctionRate: 0
    },
    pendingItems: [],
    history: []
  };
}

// ⚠️ 页面结构体**不能**与 Models 的 `StudentDetail` 接口同名
// （arkts-unique-names：类型名必须唯一，否则 import 与本地声明冲突）
/**
 * 学生详情 —— 已改为 navDestination 页面（由 Index 的 PageMap 注册）。
 *
 * ⚠️ 必须包在 `NavDestination` 里（子页面根组件的要求）。
 * 入参不走 `onReady(ctx)`——那个 `param` 是 `Object` 类型，会被 ArkTS 的
 * `arkts-no-any-unknown` 拦下；改用 `Nav.ets` 的 `takeStudentId()`。
 */
@Component
export struct StudentDetailPage {
  @Consume('pathStack') pathStack: NavPathStack;
  @State private classId: number = 1;
  @State private studentId: number = 3;
  @State private d: StudentDetail = emptyStudentDetail();

  aboutToAppear() {
    // classId 取会话态（首启建班时已写入），不再从路由参数猜
    this.classId = classId();
    // 入参由 pushStudentDetail 存到模块级，这里取走即清空
    this.studentId = takeStudentId(this.studentId);
    this.d = repo().getStudent(this.classId, this.studentId);
  }

  /** 姓名取末字做头像圆形（原型用「王」） */
  private avatar(): string {
    return this.d.name ? this.d.name.substring(this.d.name.length - 1) : '?';
  }

  build() {
    NavDestination() {
      Column() {
        TopBar({
          title: '学生详情',
          showBack: true,
          onBack: () => popPage(this.pathStack)
        })

      Scroll() {
        Column({ space: Space.S6 }) {
          /* ── 身份区：头像 + 姓名 + 预警 + 学号 ── */
          Row({ space: Space.S4 }) {
            Text(this.avatar())
              .fontSize(TypeScale.TITLE_MD)
              .fontWeight(Weight.SEMIBOLD)
              .fontColor('#ffffff')
              .width(48)
              .height(48)
              .textAlign(TextAlign.Center)
              .backgroundColor(Skeleton.ACCENT)
              .borderRadius(Radius.FULL)
            Column({ space: Space.S1 }) {
              Row({ space: Space.S2 }) {
                Text(this.d.name)
                  .fontSize(TypeScale.TITLE_LG)
                  .fontWeight(Weight.SEMIBOLD)
                  .fontColor(Skeleton.TEXT_PRIMARY)
                if (this.d.severity) {
                  SeverityBadge({ severity: this.d.severity })
                }
              }
              Text(`学号：${this.d.studentNumber}`)
                .fontSize(TypeScale.BODY_SM)
                .fontColor(Skeleton.TEXT_MUTED)
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)
          }
          .width('100%')

          /* ── 三项统计 ── */
          Row({ space: Space.S3 }) {
            StatCard({
              label: '作业次数', value: `${this.d.stat ? this.d.stat.assignmentCount : 0}`,
              subtext: '', accent: 'muted'
            })
            StatCard({
              label: '提交率', value: `${this.d.stat ? this.d.stat.submittedRate : 0}%`,
              subtext: this.d.stat ? `${this.d.stat.submitted}/${this.d.stat.assignmentCount}` : '',
              accent: 'ok'
            })
            StatCard({
              label: '订正率', value: `${this.d.stat ? this.d.stat.correctionRate : 0}%`,
              subtext: this.d.stat ? `${this.d.stat.correctionDone}/${this.d.stat.submitted}` : '',
              accent: 'warn'
            })
          }
          .width('100%')

          /* ── 订正追踪 ── */
          Column() {
            SectionHeader({ title: '订正追踪', linkText: '查看全部' })
            Column({ space: Space.S3 }) {
              // ⚠️ ArkTS 禁隐式 any：ForEach 的回调参数与 key 生成器都要显式标注类型
              ForEach(this.d.pendingItems ? this.d.pendingItems : [], (p: PendingItem) => {
                Row({ space: Space.S3 }) {
                  Text(p.subject.substring(0, 1))
                    .fontSize(TypeScale.BODY_MD)
                    .fontColor(Skeleton.TEXT_PRIMARY)
                    .width(28)
                    .height(28)
                    .textAlign(TextAlign.Center)
                    .backgroundColor(Skeleton.PANEL_2)
                    .borderRadius(Radius.FULL)
                  Column({ space: 2 }) {
                    Text(p.title)
                      .fontSize(TypeScale.BODY_MD)
                      .fontColor(Skeleton.TEXT_PRIMARY)
                    Text(p.dueHint)
                      .fontSize(TypeScale.LABEL_SM)
                      .fontColor(p.dueHint.indexOf('逾期') >= 0 ? Level.URGENT : Level.WARN)
                  }
                  .alignItems(HorizontalAlign.Start)
                  .layoutWeight(1)
                  Text('›').fontSize(TypeScale.TITLE_MD).fontColor(Skeleton.TEXT_MUTED)
                }
                .width('100%')
                .padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 })
                .backgroundColor(Skeleton.PANEL)
                .borderRadius(Radius.LG)
              }, (p: PendingItem) => p.title)
            }
            .width('100%')
          }
          .width('100%')

          /* ── 作业历史时间轴 ── */
          Column() {
            SectionHeader({ title: '作业历史' })
            Column() {
              ForEach(this.d.history ? this.d.history : [], (r: StudentRecord, idx: number) => {
                TimelineItem({
                  data: r,
                  isLast: idx === (this.d.history.length - 1)
                })
              }, (r: StudentRecord) => `${r.assignmentId}`)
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
    }
    .title('学生详情')
  }
}