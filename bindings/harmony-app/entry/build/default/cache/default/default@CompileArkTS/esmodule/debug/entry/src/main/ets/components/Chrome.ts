if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface BottomNav_Params {
    active?: string;
    tabs?: NavTab[];
    /** 选中回调：由父页面切 @State tab，**本组件不跳路由** */
    onSelect?: (key: string) => void;
}
interface TopBar_Params {
    title?: string;
    subtitle?: string;
    badge?: number;
    showBack?: boolean;
    onBack?: () => void;
}
import { Skeleton, Space, TypeScale, Weight, Radius, Level } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { TAB_DASHBOARD, TAB_ASSIGNMENTS, TAB_ALERTS } from "@bundle:com.drafftink.homework/entry/ets/common/Nav";
/** 底部 Tab 定义 */
// ⚠️ ArkTS 不支持构造函数的参数属性（`constructor(public x: T)`）
// ——必须显式声明字段再逐个赋值（arkts-no-ctor-prop-decls）。
export class NavTab {
    public key: string;
    public icon: string;
    public label: string;
    constructor(key: string, icon: string, label: string) {
        this.key = key;
        this.icon = icon;
        this.label = label;
    }
}
export class TopBar extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__title = new SynchedPropertySimpleOneWayPU(params.title, this, "title");
        this.__subtitle = new SynchedPropertySimpleOneWayPU(params.subtitle, this, "subtitle");
        this.__badge = new SynchedPropertySimpleOneWayPU(params.badge, this, "badge");
        this.__showBack = new SynchedPropertySimpleOneWayPU(params.showBack, this, "showBack");
        this.onBack = undefined;
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: TopBar_Params) {
        if (params.title === undefined) {
            this.__title.set('');
        }
        if (params.subtitle === undefined) {
            this.__subtitle.set('');
        }
        if (params.badge === undefined) {
            this.__badge.set(0);
        }
        if (params.showBack === undefined) {
            this.__showBack.set(false);
        }
        if (params.onBack !== undefined) {
            this.onBack = params.onBack;
        }
    }
    updateStateVars(params: TopBar_Params) {
        this.__title.reset(params.title);
        this.__subtitle.reset(params.subtitle);
        this.__badge.reset(params.badge);
        this.__showBack.reset(params.showBack);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__title.purgeDependencyOnElmtId(rmElmtId);
        this.__subtitle.purgeDependencyOnElmtId(rmElmtId);
        this.__badge.purgeDependencyOnElmtId(rmElmtId);
        this.__showBack.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__title.aboutToBeDeleted();
        this.__subtitle.aboutToBeDeleted();
        this.__badge.aboutToBeDeleted();
        this.__showBack.aboutToBeDeleted();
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
    private __subtitle: SynchedPropertySimpleOneWayPU<string>;
    get subtitle() {
        return this.__subtitle.get();
    }
    set subtitle(newValue: string) {
        this.__subtitle.set(newValue);
    }
    /** 未处理预警数；>0 才显示铃铛与角标 */
    private __badge: SynchedPropertySimpleOneWayPU<number>;
    get badge() {
        return this.__badge.get();
    }
    set badge(newValue: number) {
        this.__badge.set(newValue);
    }
    /** 显示返回箭头（详情页用） */
    private __showBack: SynchedPropertySimpleOneWayPU<boolean>;
    get showBack() {
        return this.__showBack.get();
    }
    set showBack(newValue: boolean) {
        this.__showBack.set(newValue);
    }
    private onBack?: () => void;
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width('100%');
            Row.padding({ left: Space.S4, right: Space.S4, top: Space.S4, bottom: Space.S3 });
            Row.backgroundColor(Skeleton.BG);
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (this.showBack) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Text.create('←');
                        Text.fontSize(TypeScale.TITLE_LG);
                        Text.fontColor(Skeleton.TEXT_PRIMARY);
                        Text.width(28);
                        Text.onClick(() => {
                            if (this.onBack) {
                                this.onBack();
                            }
                            // 没有 onBack 时不做任何事——调用方应传 pathStack.pop()，
                            // 这里不再自己 import router（已弃用）
                        });
                    }, Text);
                    Text.pop();
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Blank.create();
                        Blank.width(Space.S2);
                    }, Blank);
                    Blank.pop();
                });
            }
        }, If);
        If.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: 2 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.title);
            Text.fontSize(TypeScale.TITLE_LG);
            Text.fontWeight(Weight.SEMIBOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (this.subtitle.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Text.create(this.subtitle);
                        Text.fontSize(TypeScale.BODY_SM);
                        Text.fontColor(Skeleton.TEXT_MUTED);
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
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            // ⚠️ Bell + 角标仅在首页出现（其余页无 badge）
            if (this.badge > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Stack.create({ alignContent: Alignment.TopEnd });
                    }, Stack);
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Text.create('🔔');
                        Text.fontSize(TypeScale.TITLE_LG);
                    }, Text);
                    Text.pop();
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Text.create(`${this.badge}`);
                        Text.fontSize(TypeScale.LABEL_SM);
                        Text.fontColor('#ffffff');
                        Text.backgroundColor(Level.URGENT);
                        Text.borderRadius(Radius.FULL);
                        Text.padding({ left: 5, right: 5, top: 1, bottom: 1 });
                        Text.margin({ left: -10, top: -4 });
                    }, Text);
                    Text.pop();
                    Stack.pop();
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
export class BottomNav extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__active = new SynchedPropertySimpleOneWayPU(params.active, this, "active");
        this.__tabs = new SynchedPropertyObjectOneWayPU(params.tabs, this, "tabs");
        this.onSelect = undefined;
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: BottomNav_Params) {
        if (params.active === undefined) {
            this.__active.set(TAB_DASHBOARD);
        }
        if (params.tabs === undefined) {
            this.__tabs.set([
                new NavTab(TAB_DASHBOARD, '📊', '概览'),
                new NavTab(TAB_ASSIGNMENTS, '📝', '作业'),
                new NavTab(TAB_ALERTS, '⚠️', '预警')
            ]);
        }
        if (params.onSelect !== undefined) {
            this.onSelect = params.onSelect;
        }
    }
    updateStateVars(params: BottomNav_Params) {
        this.__active.reset(params.active);
        this.__tabs.reset(params.tabs);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__active.purgeDependencyOnElmtId(rmElmtId);
        this.__tabs.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__active.aboutToBeDeleted();
        this.__tabs.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    /** 当前激活的 Tab key */
    private __active: SynchedPropertySimpleOneWayPU<string>;
    get active() {
        return this.__active.get();
    }
    set active(newValue: string) {
        this.__active.set(newValue);
    }
    /** Tab 列表（由 Index 提供，避免本组件再写死一份） */
    private __tabs: SynchedPropertySimpleOneWayPU<NavTab[]>;
    get tabs() {
        return this.__tabs.get();
    }
    set tabs(newValue: NavTab[]) {
        this.__tabs.set(newValue);
    }
    /** 选中回调：由父页面切 @State tab，**本组件不跳路由** */
    private onSelect?: (key: string) => void;
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width('100%');
            Row.backgroundColor(Skeleton.PANEL);
            Row.border({ width: { top: 1 }, color: Skeleton.BORDER });
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            ForEach.create();
            const forEachItemGenFunction = _item => {
                const tab = _item;
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create({ space: 2 });
                    Column.layoutWeight(1);
                    Column.padding({ top: Space.S2, bottom: Space.S3 });
                    Column.alignItems(HorizontalAlign.Center);
                    Column.onClick(() => {
                        if (this.onSelect) {
                            this.onSelect(tab.key);
                        }
                    });
                    Column.opacity(tab.key === this.active ? 1.0 : 0.55);
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(tab.icon);
                    Text.fontSize(TypeScale.TITLE_MD);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(tab.label);
                    Text.fontSize(TypeScale.LABEL_SM);
                }, Text);
                Text.pop();
                Column.pop();
            };
            this.forEachUpdateFunction(elmtId, this.tabs, forEachItemGenFunction, (tab: NavTab) => tab.key, false, false);
        }, ForEach);
        ForEach.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
