if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface SummaryCard_Params {
    label?: string;
    value?: string;
    subtext?: string;
    accent?: string;
}
interface StatCard_Params {
    label?: string;
    value?: string;
    subtext?: string;
    accent?: string;
    highlight?: string;
}
interface SectionHeader_Params {
    title?: string;
    linkText?: string;
    onLink?: () => void;
}
import { Skeleton, Space, Radius, TypeScale, Weight, Level } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
export class Accent {
    static of(x25: string): string {
        switch (x25) {
            case 'ok':
                return Level.OK;
            case 'warn':
                return Level.WARN;
            case 'urgent':
                return Level.URGENT;
            case 'watch':
                return Level.WATCH;
            default:
                return Skeleton.TEXT_MUTED;
        }
    }
}
export class SectionHeader extends ViewPU {
    constructor(r25, s25, t25, u25 = -1, v25 = undefined, w25) {
        super(r25, t25, u25, w25);
        if (typeof v25 === "function") {
            this.paramsGenerator_ = v25;
        }
        this.__title = new SynchedPropertySimpleOneWayPU(s25.title, this, "title");
        this.__linkText = new SynchedPropertySimpleOneWayPU(s25.linkText, this, "linkText");
        this.onLink = undefined;
        this.setInitiallyProvidedValue(s25);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(q25: SectionHeader_Params) {
        if (q25.title === undefined) {
            this.__title.set('');
        }
        if (q25.linkText === undefined) {
            this.__linkText.set('');
        }
        if (q25.onLink !== undefined) {
            this.onLink = q25.onLink;
        }
    }
    updateStateVars(p25: SectionHeader_Params) {
        this.__title.reset(p25.title);
        this.__linkText.reset(p25.linkText);
    }
    purgeVariableDependenciesOnElmtId(o25) {
        this.__title.purgeDependencyOnElmtId(o25);
        this.__linkText.purgeDependencyOnElmtId(o25);
    }
    aboutToBeDeleted() {
        this.__title.aboutToBeDeleted();
        this.__linkText.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __title: SynchedPropertySimpleOneWayPU<string>;
    get title() {
        return this.__title.get();
    }
    set title(n25: string) {
        this.__title.set(n25);
    }
    private __linkText: SynchedPropertySimpleOneWayPU<string>;
    get linkText() {
        return this.__linkText.get();
    }
    set linkText(m25: string) {
        this.__linkText.set(m25);
    }
    private onLink?: () => void;
    initialRender() {
        this.observeComponentCreation2((k25, l25) => {
            Row.create();
            Row.width('100%');
            Row.margin({ bottom: Space.S3 });
        }, Row);
        this.observeComponentCreation2((i25, j25) => {
            Text.create(this.title);
            Text.fontSize(TypeScale.TITLE_MD);
            Text.fontWeight(Weight.SEMIBOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
            Text.layoutWeight(1);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((e25, f25) => {
            If.create();
            if (this.linkText.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((g25, h25) => {
                        Text.create(`${this.linkText} ›`);
                        Text.fontSize(TypeScale.BODY_SM);
                        Text.fontColor(Skeleton.ACCENT);
                        Text.onClick(() => {
                            if (this.onLink) {
                                this.onLink();
                            }
                        });
                    }, Text);
                    Text.pop();
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                });
            }
        }, If);
        If.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(d25: Object): void {
    }
}
export class StatCard extends ViewPU {
    constructor(x24, y24, z24, a25 = -1, b25 = undefined, c25) {
        super(x24, z24, a25, c25);
        if (typeof b25 === "function") {
            this.paramsGenerator_ = b25;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(y24.label, this, "label");
        this.__value = new SynchedPropertySimpleOneWayPU(y24.value, this, "value");
        this.__subtext = new SynchedPropertySimpleOneWayPU(y24.subtext, this, "subtext");
        this.__accent = new SynchedPropertySimpleOneWayPU(y24.accent, this, "accent");
        this.__highlight = new SynchedPropertySimpleOneWayPU(y24.highlight, this, "highlight");
        this.setInitiallyProvidedValue(y24);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(w24: StatCard_Params) {
        if (w24.label === undefined) {
            this.__label.set('');
        }
        if (w24.value === undefined) {
            this.__value.set('');
        }
        if (w24.subtext === undefined) {
            this.__subtext.set('');
        }
        if (w24.accent === undefined) {
            this.__accent.set('muted');
        }
        if (w24.highlight === undefined) {
            this.__highlight.set('');
        }
    }
    updateStateVars(v24: StatCard_Params) {
        this.__label.reset(v24.label);
        this.__value.reset(v24.value);
        this.__subtext.reset(v24.subtext);
        this.__accent.reset(v24.accent);
        this.__highlight.reset(v24.highlight);
    }
    purgeVariableDependenciesOnElmtId(u24) {
        this.__label.purgeDependencyOnElmtId(u24);
        this.__value.purgeDependencyOnElmtId(u24);
        this.__subtext.purgeDependencyOnElmtId(u24);
        this.__accent.purgeDependencyOnElmtId(u24);
        this.__highlight.purgeDependencyOnElmtId(u24);
    }
    aboutToBeDeleted() {
        this.__label.aboutToBeDeleted();
        this.__value.aboutToBeDeleted();
        this.__subtext.aboutToBeDeleted();
        this.__accent.aboutToBeDeleted();
        this.__highlight.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __label: SynchedPropertySimpleOneWayPU<string>;
    get label() {
        return this.__label.get();
    }
    set label(t24: string) {
        this.__label.set(t24);
    }
    private __value: SynchedPropertySimpleOneWayPU<string>;
    get value() {
        return this.__value.get();
    }
    set value(s24: string) {
        this.__value.set(s24);
    }
    private __subtext: SynchedPropertySimpleOneWayPU<string>;
    get subtext() {
        return this.__subtext.get();
    }
    set subtext(r24: string) {
        this.__subtext.set(r24);
    }
    private __accent: SynchedPropertySimpleOneWayPU<string>;
    get accent() {
        return this.__accent.get();
    }
    set accent(q24: string) {
        this.__accent.set(q24);
    }
    private __highlight: SynchedPropertySimpleOneWayPU<string>;
    get highlight() {
        return this.__highlight.get();
    }
    set highlight(p24: string) {
        this.__highlight.set(p24);
    }
    initialRender() {
        this.observeComponentCreation2((n24, o24) => {
            Row.create();
            Row.width('100%');
            Row.backgroundColor(Skeleton.PANEL);
            Row.borderRadius(Radius.LG);
        }, Row);
        this.observeComponentCreation2((l24, m24) => {
            Row.create();
            Row.width(3);
            Row.height('100%');
            Row.backgroundColor(Accent.of(this.accent));
            Row.borderRadius(Radius.SM);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((j24, k24) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.padding({ left: Space.S3, top: Space.S3, bottom: Space.S3 });
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((h24, i24) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((f24, g24) => {
            Text.create(this.value);
            Text.fontSize(TypeScale.DISPLAY_MD);
            Text.fontWeight(Weight.BOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((r23, s23) => {
            If.create();
            if (this.subtext.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((t23, u23) => {
                        If.create();
                        if (this.highlight.length > 0 && this.subtext.indexOf(this.highlight) >= 0) {
                            this.ifElseBranchUpdateFunction(0, () => {
                                this.observeComponentCreation2((d24, e24) => {
                                    Row.create({ space: 2 });
                                }, Row);
                                this.observeComponentCreation2((b24, c24) => {
                                    Text.create(this.subtext.substring(0, this.subtext.indexOf(this.highlight)));
                                    Text.fontSize(TypeScale.BODY_SM);
                                    Text.fontColor(Skeleton.TEXT_MUTED);
                                }, Text);
                                Text.pop();
                                this.observeComponentCreation2((z23, a24) => {
                                    Text.create(this.highlight);
                                    Text.fontSize(TypeScale.BODY_SM);
                                    Text.fontWeight(Weight.MEDIUM);
                                    Text.fontColor(Level.URGENT);
                                }, Text);
                                Text.pop();
                                this.observeComponentCreation2((x23, y23) => {
                                    Text.create(this.subtext.substring(this.subtext.indexOf(this.highlight) + this.highlight.length));
                                    Text.fontSize(TypeScale.BODY_SM);
                                    Text.fontColor(Skeleton.TEXT_MUTED);
                                }, Text);
                                Text.pop();
                                Row.pop();
                            });
                        }
                        else {
                            this.ifElseBranchUpdateFunction(1, () => {
                                this.observeComponentCreation2((v23, w23) => {
                                    Text.create(this.subtext);
                                    Text.fontSize(TypeScale.BODY_SM);
                                    Text.fontColor(Skeleton.TEXT_MUTED);
                                }, Text);
                                Text.pop();
                            });
                        }
                    }, If);
                    If.pop();
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                });
            }
        }, If);
        If.pop();
        Column.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(q23: Object): void {
    }
}
export class SummaryCard extends ViewPU {
    constructor(k23, l23, m23, n23 = -1, o23 = undefined, p23) {
        super(k23, m23, n23, p23);
        if (typeof o23 === "function") {
            this.paramsGenerator_ = o23;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(l23.label, this, "label");
        this.__value = new SynchedPropertySimpleOneWayPU(l23.value, this, "value");
        this.__subtext = new SynchedPropertySimpleOneWayPU(l23.subtext, this, "subtext");
        this.__accent = new SynchedPropertySimpleOneWayPU(l23.accent, this, "accent");
        this.setInitiallyProvidedValue(l23);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(j23: SummaryCard_Params) {
        if (j23.label === undefined) {
            this.__label.set('');
        }
        if (j23.value === undefined) {
            this.__value.set('');
        }
        if (j23.subtext === undefined) {
            this.__subtext.set('');
        }
        if (j23.accent === undefined) {
            this.__accent.set('accent');
        }
    }
    updateStateVars(i23: SummaryCard_Params) {
        this.__label.reset(i23.label);
        this.__value.reset(i23.value);
        this.__subtext.reset(i23.subtext);
        this.__accent.reset(i23.accent);
    }
    purgeVariableDependenciesOnElmtId(h23) {
        this.__label.purgeDependencyOnElmtId(h23);
        this.__value.purgeDependencyOnElmtId(h23);
        this.__subtext.purgeDependencyOnElmtId(h23);
        this.__accent.purgeDependencyOnElmtId(h23);
    }
    aboutToBeDeleted() {
        this.__label.aboutToBeDeleted();
        this.__value.aboutToBeDeleted();
        this.__subtext.aboutToBeDeleted();
        this.__accent.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __label: SynchedPropertySimpleOneWayPU<string>;
    get label() {
        return this.__label.get();
    }
    set label(g23: string) {
        this.__label.set(g23);
    }
    private __value: SynchedPropertySimpleOneWayPU<string>;
    get value() {
        return this.__value.get();
    }
    set value(f23: string) {
        this.__value.set(f23);
    }
    private __subtext: SynchedPropertySimpleOneWayPU<string>;
    get subtext() {
        return this.__subtext.get();
    }
    set subtext(e23: string) {
        this.__subtext.set(e23);
    }
    private __accent: SynchedPropertySimpleOneWayPU<string>;
    get accent() {
        return this.__accent.get();
    }
    set accent(d23: string) {
        this.__accent.set(d23);
    }
    initialRender() {
        this.observeComponentCreation2((b23, c23) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
            Column.padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 });
            Column.backgroundColor(Skeleton.PANEL);
            Column.borderRadius(Radius.LG);
        }, Column);
        this.observeComponentCreation2((z22, a23) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((x22, y22) => {
            Text.create(this.value);
            Text.fontSize(TypeScale.DISPLAY_MD);
            Text.fontWeight(Weight.BOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((v22, w22) => {
            Text.create(this.subtext);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(u22: Object): void {
    }
}
