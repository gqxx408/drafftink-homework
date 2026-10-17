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
/** 统计卡的左侧语义色条取色 */
export class Accent {
    static of(kind: string): string {
        switch (kind) {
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
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__title = new SynchedPropertySimpleOneWayPU(params.title, this, "title");
        this.__linkText = new SynchedPropertySimpleOneWayPU(params.linkText, this, "linkText");
        this.onLink = undefined;
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: SectionHeader_Params) {
        if (params.title === undefined) {
            this.__title.set('');
        }
        if (params.linkText === undefined) {
            this.__linkText.set('');
        }
        if (params.onLink !== undefined) {
            this.onLink = params.onLink;
        }
    }
    updateStateVars(params: SectionHeader_Params) {
        this.__title.reset(params.title);
        this.__linkText.reset(params.linkText);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__title.purgeDependencyOnElmtId(rmElmtId);
        this.__linkText.purgeDependencyOnElmtId(rmElmtId);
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
    set title(newValue: string) {
        this.__title.set(newValue);
    }
    private __linkText: SynchedPropertySimpleOneWayPU<string>;
    get linkText() {
        return this.__linkText.get();
    }
    set linkText(newValue: string) {
        this.__linkText.set(newValue);
    }
    private onLink?: () => void;
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width('100%');
            Row.margin({ bottom: Space.S3 });
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.title);
            Text.fontSize(TypeScale.TITLE_MD);
            Text.fontWeight(Weight.SEMIBOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
            Text.layoutWeight(1);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (this.linkText.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class StatCard extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(params.label, this, "label");
        this.__value = new SynchedPropertySimpleOneWayPU(params.value, this, "value");
        this.__subtext = new SynchedPropertySimpleOneWayPU(params.subtext, this, "subtext");
        this.__accent = new SynchedPropertySimpleOneWayPU(params.accent, this, "accent");
        this.__highlight = new SynchedPropertySimpleOneWayPU(params.highlight, this, "highlight");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: StatCard_Params) {
        if (params.label === undefined) {
            this.__label.set('');
        }
        if (params.value === undefined) {
            this.__value.set('');
        }
        if (params.subtext === undefined) {
            this.__subtext.set('');
        }
        if (params.accent === undefined) {
            this.__accent.set('muted');
        }
        if (params.highlight === undefined) {
            this.__highlight.set('');
        }
    }
    updateStateVars(params: StatCard_Params) {
        this.__label.reset(params.label);
        this.__value.reset(params.value);
        this.__subtext.reset(params.subtext);
        this.__accent.reset(params.accent);
        this.__highlight.reset(params.highlight);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__label.purgeDependencyOnElmtId(rmElmtId);
        this.__value.purgeDependencyOnElmtId(rmElmtId);
        this.__subtext.purgeDependencyOnElmtId(rmElmtId);
        this.__accent.purgeDependencyOnElmtId(rmElmtId);
        this.__highlight.purgeDependencyOnElmtId(rmElmtId);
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
    set label(newValue: string) {
        this.__label.set(newValue);
    }
    private __value: SynchedPropertySimpleOneWayPU<string>;
    get value() {
        return this.__value.get();
    }
    set value(newValue: string) {
        this.__value.set(newValue);
    }
    private __subtext: SynchedPropertySimpleOneWayPU<string>;
    get subtext() {
        return this.__subtext.get();
    }
    set subtext(newValue: string) {
        this.__subtext.set(newValue);
    }
    /** 左侧色条语义：ok / warn / urgent / watch / muted */
    private __accent: SynchedPropertySimpleOneWayPU<string>;
    get accent() {
        return this.__accent.get();
    }
    set accent(newValue: string) {
        this.__accent.set(newValue);
    }
    /** 副文本里需要高亮的片段（如「未交 <b>4</b> 人」），传 null 则不高亮 */
    private __highlight: SynchedPropertySimpleOneWayPU<string>;
    get highlight() {
        return this.__highlight.get();
    }
    set highlight(newValue: string) {
        this.__highlight.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width('100%');
            Row.backgroundColor(Skeleton.PANEL);
            Row.borderRadius(Radius.LG);
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 左侧 3px 语义色条
            Row.create();
            // 左侧 3px 语义色条
            Row.width(3);
            // 左侧 3px 语义色条
            Row.height('100%');
            // 左侧 3px 语义色条
            Row.backgroundColor(Accent.of(this.accent));
            // 左侧 3px 语义色条
            Row.borderRadius(Radius.SM);
        }, Row);
        // 左侧 3px 语义色条
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.padding({ left: Space.S3, top: Space.S3, bottom: Space.S3 });
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.value);
            Text.fontSize(TypeScale.DISPLAY_MD);
            Text.fontWeight(Weight.BOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (this.subtext.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        If.create();
                        if (this.highlight.length > 0 && this.subtext.indexOf(this.highlight) >= 0) {
                            this.ifElseBranchUpdateFunction(0, () => {
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
                                    // 原型 subtext 里有一个需要着色的高亮片段（如「未交 4 人」里的 4）。
                                    // 拆成两段 Text 并排——比在字符串里塞富文本模板可靠
                                    // （{{c.x}} 只对 TextAttribute.text() 生效，Text(string) 不吃）。
                                    Row.create({ space: 2 });
                                }, Row);
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
                                    Text.create(this.subtext.substring(0, this.subtext.indexOf(this.highlight)));
                                    Text.fontSize(TypeScale.BODY_SM);
                                    Text.fontColor(Skeleton.TEXT_MUTED);
                                }, Text);
                                Text.pop();
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
                                    Text.create(this.highlight);
                                    Text.fontSize(TypeScale.BODY_SM);
                                    Text.fontWeight(Weight.MEDIUM);
                                    Text.fontColor(Level.URGENT);
                                }, Text);
                                Text.pop();
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
                                    Text.create(this.subtext.substring(this.subtext.indexOf(this.highlight) + this.highlight.length));
                                    Text.fontSize(TypeScale.BODY_SM);
                                    Text.fontColor(Skeleton.TEXT_MUTED);
                                }, Text);
                                Text.pop();
                                // 原型 subtext 里有一个需要着色的高亮片段（如「未交 4 人」里的 4）。
                                // 拆成两段 Text 并排——比在字符串里塞富文本模板可靠
                                // （{{c.x}} 只对 TextAttribute.text() 生效，Text(string) 不吃）。
                                Row.pop();
                            });
                        }
                        else {
                            this.ifElseBranchUpdateFunction(1, () => {
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class SummaryCard extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(params.label, this, "label");
        this.__value = new SynchedPropertySimpleOneWayPU(params.value, this, "value");
        this.__subtext = new SynchedPropertySimpleOneWayPU(params.subtext, this, "subtext");
        this.__accent = new SynchedPropertySimpleOneWayPU(params.accent, this, "accent");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: SummaryCard_Params) {
        if (params.label === undefined) {
            this.__label.set('');
        }
        if (params.value === undefined) {
            this.__value.set('');
        }
        if (params.subtext === undefined) {
            this.__subtext.set('');
        }
        if (params.accent === undefined) {
            this.__accent.set('accent');
        }
    }
    updateStateVars(params: SummaryCard_Params) {
        this.__label.reset(params.label);
        this.__value.reset(params.value);
        this.__subtext.reset(params.subtext);
        this.__accent.reset(params.accent);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__label.purgeDependencyOnElmtId(rmElmtId);
        this.__value.purgeDependencyOnElmtId(rmElmtId);
        this.__subtext.purgeDependencyOnElmtId(rmElmtId);
        this.__accent.purgeDependencyOnElmtId(rmElmtId);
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
    set label(newValue: string) {
        this.__label.set(newValue);
    }
    private __value: SynchedPropertySimpleOneWayPU<string>;
    get value() {
        return this.__value.get();
    }
    set value(newValue: string) {
        this.__value.set(newValue);
    }
    private __subtext: SynchedPropertySimpleOneWayPU<string>;
    get subtext() {
        return this.__subtext.get();
    }
    set subtext(newValue: string) {
        this.__subtext.set(newValue);
    }
    private __accent: SynchedPropertySimpleOneWayPU<string>;
    get accent() {
        return this.__accent.get();
    }
    set accent(newValue: string) {
        this.__accent.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
            Column.padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 });
            Column.backgroundColor(Skeleton.PANEL);
            Column.borderRadius(Radius.LG);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.value);
            Text.fontSize(TypeScale.DISPLAY_MD);
            Text.fontWeight(Weight.BOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
