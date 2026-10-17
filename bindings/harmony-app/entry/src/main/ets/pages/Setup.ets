/**
 * 首启 Setup —— 库里没有班级时显示。
 *
 * 设计意图：老师第一次打开 App，两步把真实数据灌进去——建班、导学生名单。
 * 之后所有页面都按 Session 里的 classId 取数，不再有假数据。
 *
 * 对应原型里没有这一页（原型是静态设计稿）；这是接真实数据必需的一环。
 */

import { Skeleton, Space, Radius, TypeScale, Weight } from '../common/Theme';
import { createClass, importStudents } from '../common/Bootstrap';

/**
 * 首启 Setup —— 已改为 Index 的 Tab 内容（不再独立 @Entry）。
 *
 * 建班导学生完成后通过 `onDone` 通知 Index 切到 Dashboard，
 * 不再自己 `router.replaceUrl`（已弃用）。
 */
@Component
export struct SetupPage {
  /** 完成建班 + 导学生后调用；由 Index 负责切 Tab */
  onDone?: () => void = undefined;
  @State private className: string = '';
  @State private roster: string = '';
  @State private error: string = '';
  @State private busy: boolean = false;

  /** 名单解析预览（边打边看到导几个人） */
  private previewCount(): number {
    const lines: string[] = this.roster
      .split('\n')
      .filter((l: string) => {
        const t: string = l.trim();
        return t.length > 0 && !t.startsWith('#');
      });
    return lines.length;
  }

  private submit(): void {
    this.error = '';
    const name: string = this.className.trim();
    if (name.length === 0) {
      this.error = '请先填班级名称';
      return;
    }
    if (this.previewCount() === 0) {
      this.error = '请先填学生名单（每行一位：学号 姓名）';
      return;
    }

    this.busy = true;
    try {
      // 1) 建班（driver 自己定 teacher 归属，§6）
      const classId: number = createClass(name);
      // 2) 导学生。学号重复会抛 Conflict——原样透出，不吞
      const n: number = importStudents(classId, this.roster);
      if (n === 0) {
        this.error = '没有解析出有效行；每行格式应为「学号 姓名」';
        this.busy = false;
        return;
      }
      // 3) 通知 Index 切到 Dashboard（本页不自己跳路由）
      if (this.onDone) {
        this.onDone();
      }
    } catch (e) {
      // §6：错误信息不含敏感细节；这里原样显示 driver 给的 message
      this.error = `导入失败：${e}`;
      this.busy = false;
    }
  }

  build() {
    Column({ space: Space.S6 }) {
      /* ── 标题区 ── */
      Column({ space: Space.S2 }) {
        Text('欢迎使用作业统计')
          .fontSize(TypeScale.DISPLAY_MD)
          .fontWeight(Weight.BOLD)
          .fontColor(Skeleton.TEXT_PRIMARY)
        Text('先把班级和学生名单建好，之后就能看真实数据了')
          .fontSize(TypeScale.BODY_MD)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')

      /* ── 班级名称 ── */
      Column({ space: Space.S2 }) {
        Text('班级名称')
          .fontSize(TypeScale.LABEL_LG)
          .fontColor(Skeleton.TEXT_MUTED)
        TextInput({ placeholder: '例如：初三（2）班', text: this.className })
          .onChange((v: string) => {
            this.className = v;
          })
          .backgroundColor(Skeleton.PANEL)
          .borderRadius(Radius.MD)
          .padding(Space.S3)
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')

      /* ── 学生名单 ── */
      Column({ space: Space.S2 }) {
        Row() {
          Text('学生名单')
            .fontSize(TypeScale.LABEL_LG)
            .fontColor(Skeleton.TEXT_MUTED)
          Blank().layoutWeight(1)
          Text(`已识别 ${this.previewCount()} 人`)
            .fontSize(TypeScale.LABEL_SM)
            .fontColor(Skeleton.ACCENT)
        }
        .width('100%')

        TextArea({ placeholder: '每行一位学生：学号 姓名\n例如：\n20260101 张明轩\n20260102 李思琪' })
          .onChange((v: string) => {
            this.roster = v;
          })
          .height(220)
          .backgroundColor(Skeleton.PANEL)
          .borderRadius(Radius.MD)
          .padding(Space.S3)

        Text('支持空格 / 逗号分隔；# 开头的行会被忽略')
          .fontSize(TypeScale.BODY_SM)
          .fontColor(Skeleton.TEXT_MUTED)
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')

      /* ── 错误提示 ── */
      if (this.error.length > 0) {
        Text(this.error)
          .fontSize(TypeScale.BODY_SM)
          .fontColor('#ff5c5c')
          .width('100%')
      }

      /* ── 提交 ── */
      Button(this.busy ? '正在导入…' : '开始使用')
        .fontSize(TypeScale.TITLE_MD)
        .fontWeight(Weight.SEMIBOLD)
        .backgroundColor(this.busy ? Skeleton.PANEL_2 : Skeleton.ACCENT)
        .fontColor('#ffffff')
        .borderRadius(Radius.MD)
        .padding({ top: Space.S3, bottom: Space.S3 })
        .width('100%')
        .enabled(!this.busy)
        .onClick(() => this.submit())
    }
    .width('100%')
    .height('100%')
    .padding({ left: Space.S5, right: Space.S5, top: Space.S8 })
    .backgroundColor(Skeleton.BG)
  }
}