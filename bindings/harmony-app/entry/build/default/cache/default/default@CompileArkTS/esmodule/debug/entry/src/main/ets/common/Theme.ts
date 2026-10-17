/*
 * 主题令牌 —— 唯一色值/间距来源。
 *
 * ⚠️ 与原型 android-homework-ui/colors_and_type.css **逐字对齐**。
 * 改这里 = 改全局观感；页面/组件里**不允许**再写裸色值或魔法数字间距。
 *
 * 设计原则（沿用原型）：少读字、少点击、少纠错、看得清。
 */
/** 骨架色 */
export class Skeleton {
    static readonly BG: string = '#14161a';
    static readonly PANEL: string = '#1c1f26';
    static readonly PANEL_2: string = '#232733';
    static readonly BORDER: string = '#2c3140';
    static readonly TEXT_PRIMARY: string = '#e6e8ee';
    static readonly TEXT_MUTED: string = '#9aa3b2';
    static readonly ACCENT: string = '#4c8dff';
}
/**
 * 预警语义色 —— 与预警分级一一对应，**禁作装饰**。
 * 排序即严重度（urgent > warn > watch > ok），可安全地按大小比较。
 */
export class Level {
    static readonly URGENT: string = '#ff5c5c'; // 🔴 紧急 High
    static readonly WARN: string = '#ffd166'; // 🟠 预警 Medium
    static readonly WATCH: string = '#b8a13c'; // 🟡 关注 Low（降饱和）
    static readonly OK: string = '#8ce99a'; // 🟢 已掌握/已处理
}
/** 错因语义色（预留：错题分析线） */
export class Cause {
    static readonly CONCEPT: string = '#c77dff';
    static readonly COMPUTE: string = '#4c8dff';
    static readonly READ: string = '#f4a261';
    static readonly CARELESS: string = '#9aa3b2';
}
/** 提交状态色 */
export class StatusColor {
    static readonly SUBMITTED: string = '#8ce99a'; // 已交
    static readonly MISSING: string = '#ff5c5c'; // 未交
    static readonly LATE: string = '#ffd166'; // 补交
    static readonly EXEMPT: string = '#9aa3b2'; // 免做
}
/** 订正状态色 */
export class CorrectionColor {
    static readonly DONE: string = '#8ce99a'; // 已订正
    static readonly PENDING: string = '#ffd166'; // 待订正
    static readonly RE: string = '#ff5c5c'; // 二次订正
    static readonly NONE: string = '#9aa3b2'; // 无需订正
}
/** 圆角 */
export class Radius {
    static readonly SM: number = 4;
    static readonly MD: number = 8;
    static readonly LG: number = 12;
    static readonly XL: number = 14;
    static readonly FULL: number = 9999;
}
/**
 * 间距阶梯（8pt 基准）。
 * 只允许引用这些值；确需非阶梯间距时在页面内加注释说明原因。
 */
export class Space {
    static readonly S1: number = 4;
    static readonly S2: number = 8;
    static readonly S3: number = 12;
    static readonly S4: number = 16;
    static readonly S5: number = 20;
    static readonly S6: number = 24;
    static readonly S8: number = 32;
}
/** 字号层级（原型以 px 表达；ArkUI 用 fp，跟随系统字号缩放） */
export class TypeScale {
    static readonly DISPLAY_LG: number = 36;
    static readonly DISPLAY_MD: number = 28;
    static readonly TITLE_LG: number = 20;
    static readonly TITLE_MD: number = 16;
    static readonly TITLE_SM: number = 14;
    static readonly BODY_LG: number = 15;
    static readonly BODY_MD: number = 14;
    static readonly BODY_SM: number = 12;
    static readonly LABEL_LG: number = 14;
    static readonly LABEL_MD: number = 13;
    static readonly LABEL_SM: number = 11;
}
export class Weight {
    static readonly REGULAR: number = 400;
    static readonly MEDIUM: number = 500;
    static readonly SEMIBOLD: number = 600;
    static readonly BOLD: number = 700;
}
/** 把 severity 字符串映射到语义色（未知值回落 muted，不编造颜色） */
export function levelColor(severity: string): string {
    switch (severity) {
        case 'High':
            return Level.URGENT;
        case 'Medium':
            return Level.WARN;
        case 'Low':
            return Level.WATCH;
        default:
            return Skeleton.TEXT_MUTED;
    }
}
/** severity → 中文档位标签 */
export function levelLabel(severity: string): string {
    switch (severity) {
        case 'High':
            return '紧急';
        case 'Medium':
            return '预警';
        case 'Low':
            return '关注';
        default:
            return '已处理';
    }
}
/** severity → emoji 圆点（原型用法，保持一致） */
export function levelDot(severity: string): string {
    switch (severity) {
        case 'High':
            return '🔴';
        case 'Medium':
            return '🟠';
        case 'Low':
            return '🟡';
        default:
            return '🟢';
    }
}
/** 提交状态 → 色 */
export function submitColor(status: string): string {
    switch (status) {
        case '已交':
            return StatusColor.SUBMITTED;
        case '补交':
            return StatusColor.LATE;
        case '免做':
            return StatusColor.EXEMPT;
        default:
            return StatusColor.MISSING;
    }
}
/** 订正状态 → 色 */
export function correctionColor(status: string): string {
    switch (status) {
        case '已订正':
            return CorrectionColor.DONE;
        case '待订正':
            return CorrectionColor.PENDING;
        case '二次订正':
            return CorrectionColor.RE;
        default:
            return CorrectionColor.NONE;
    }
}
