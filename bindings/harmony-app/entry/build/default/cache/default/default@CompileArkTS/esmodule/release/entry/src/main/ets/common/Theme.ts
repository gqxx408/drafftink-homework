export class Skeleton {
    static readonly BG: string = '#14161a';
    static readonly PANEL: string = '#1c1f26';
    static readonly PANEL_2: string = '#232733';
    static readonly BORDER: string = '#2c3140';
    static readonly TEXT_PRIMARY: string = '#e6e8ee';
    static readonly TEXT_MUTED: string = '#9aa3b2';
    static readonly ACCENT: string = '#4c8dff';
}
export class Level {
    static readonly URGENT: string = '#ff5c5c';
    static readonly WARN: string = '#ffd166';
    static readonly WATCH: string = '#b8a13c';
    static readonly OK: string = '#8ce99a';
}
export class Cause {
    static readonly CONCEPT: string = '#c77dff';
    static readonly COMPUTE: string = '#4c8dff';
    static readonly READ: string = '#f4a261';
    static readonly CARELESS: string = '#9aa3b2';
}
export class StatusColor {
    static readonly SUBMITTED: string = '#8ce99a';
    static readonly MISSING: string = '#ff5c5c';
    static readonly LATE: string = '#ffd166';
    static readonly EXEMPT: string = '#9aa3b2';
}
export class CorrectionColor {
    static readonly DONE: string = '#8ce99a';
    static readonly PENDING: string = '#ffd166';
    static readonly RE: string = '#ff5c5c';
    static readonly NONE: string = '#9aa3b2';
}
export class Radius {
    static readonly SM: number = 4;
    static readonly MD: number = 8;
    static readonly LG: number = 12;
    static readonly XL: number = 14;
    static readonly FULL: number = 9999;
}
export class Space {
    static readonly S1: number = 4;
    static readonly S2: number = 8;
    static readonly S3: number = 12;
    static readonly S4: number = 16;
    static readonly S5: number = 20;
    static readonly S6: number = 24;
    static readonly S8: number = 32;
}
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
export function levelColor(d4: string): string {
    switch (d4) {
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
export function levelLabel(c4: string): string {
    switch (c4) {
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
export function levelDot(b4: string): string {
    switch (b4) {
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
export function submitColor(a4: string): string {
    switch (a4) {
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
export function correctionColor(z3: string): string {
    switch (z3) {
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
