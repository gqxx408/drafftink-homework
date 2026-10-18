if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface BottomNav_Params {
    active?: string;
    tabs?: NavTab[];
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
export class NavTab {
    public key: string;
    public icon: string;
    public label: string;
    constructor(o19: string, p19: string, q19: string) {
        this.key = o19;
        this.icon = p19;
        this.label = q19;
    }
}
export class TopBar extends ViewPU {
    constructor(i19, j19, k19, l19 = -1, m19 = undefined, n19) {
        super(i19, k19, l19, n19);
        if (typeof m19 === "function") {
            this.paramsGenerator_ = m19;
        }
        this.__title = new SynchedPropertySimpleOneWayPU(j19.title, this, "title");
        this.__subtitle = new SynchedPropertySimpleOneWayPU(j19.subtitle, this, "subtitle");
        this.__badge = new SynchedPropertySimpleOneWayPU(j19.badge, this, "badge");
        this.__showBack = new SynchedPropertySimpleOneWayPU(j19.showBack, this, "showBack");
        this.onBack = undefined;
        this.setInitiallyProvidedValue(j19);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(h19: TopBar_Params) {
        if (h19.title === undefined) {
            this.__title.set('');
        }
        if (h19.subtitle === undefined) {
            this.__subtitle.set('');
        }
        if (h19.badge === undefined) {
            this.__badge.set(0);
        }
        if (h19.showBack === undefined) {
            this.__showBack.set(false);
        }
        if (h19.onBack !== undefined) {
            this.onBack = h19.onBack;
        }
    }
    updateStateVars(g19: TopBar_Params) {
        this.__title.reset(g19.title);
        this.__subtitle.reset(g19.subtitle);
        this.__badge.reset(g19.badge);
        this.__showBack.reset(g19.showBack);
    }
    purgeVariableDependenciesOnElmtId(f19) {
        this.__title.purgeDependencyOnElmtId(f19);
        this.__subtitle.purgeDependencyOnElmtId(f19);
        this.__badge.purgeDependencyOnElmtId(f19);
        this.__showBack.purgeDependencyOnElmtId(f19);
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
    set title(e19: string) {
        this.__title.set(e19);
    }
    private __subtitle: SynchedPropertySimpleOneWayPU<string>;
    get subtitle() {
        return this.__subtitle.get();
    }
    set subtitle(d19: string) {
        this.__subtitle.set(d19);
    }
    private __badge: SynchedPropertySimpleOneWayPU<number>;
    get badge() {
        return this.__badge.get();
    }
    set badge(c19: number) {
        this.__badge.set(c19);
    }
    private __showBack: SynchedPropertySimpleOneWayPU<boolean>;
    get showBack() {
        return this.__showBack.get();
    }
    set showBack(b19: boolean) {
        this.__showBack.set(b19);
    }
    private onBack?: () => void;
    initialRender() {
        this.observeComponentCreation2((z18, a19) => {
            Row.create();
            Row.width('100%');
            Row.padding({ left: Space.S4, right: Space.S4, top: Space.S4, bottom: Space.S3 });
            Row.backgroundColor(Skeleton.BG);
        }, Row);
        this.observeComponentCreation2((t18, u18) => {
            If.create();
            if (this.showBack) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((x18, y18) => {
                        Text.create('←');
                        Text.fontSize(TypeScale.TITLE_LG);
                        Text.fontColor(Skeleton.TEXT_PRIMARY);
                        Text.width(28);
                        Text.onClick(() => {
                            if (this.onBack) {
                                this.onBack();
                            }
                        });
                    }, Text);
                    Text.pop();
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                    this.observeComponentCreation2((v18, w18) => {
                        Blank.create();
                        Blank.width(Space.S2);
                    }, Blank);
                    Blank.pop();
                });
            }
        }, If);
        If.pop();
        this.observeComponentCreation2((r18, s18) => {
            Column.create({ space: 2 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((p18, q18) => {
            Text.create(this.title);
            Text.fontSize(TypeScale.TITLE_LG);
            Text.fontWeight(Weight.SEMIBOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((l18, m18) => {
            If.create();
            if (this.subtitle.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((n18, o18) => {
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
        this.observeComponentCreation2((d18, e18) => {
            If.create();
            if (this.badge > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((j18, k18) => {
                        Stack.create({ alignContent: Alignment.TopEnd });
                    }, Stack);
                    this.observeComponentCreation2((h18, i18) => {
                        Text.create('🔔');
                        Text.fontSize(TypeScale.TITLE_LG);
                    }, Text);
                    Text.pop();
                    this.observeComponentCreation2((f18, g18) => {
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
    public __resetStateVarsOnReuse__Internal(c18: Object): void {
    }
}
export class BottomNav extends ViewPU {
    constructor(w17, x17, y17, z17 = -1, a18 = undefined, b18) {
        super(w17, y17, z17, b18);
        if (typeof a18 === "function") {
            this.paramsGenerator_ = a18;
        }
        this.__active = new SynchedPropertySimpleOneWayPU(x17.active, this, "active");
        this.__tabs = new SynchedPropertyObjectOneWayPU(x17.tabs, this, "tabs");
        this.onSelect = undefined;
        this.setInitiallyProvidedValue(x17);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(v17: BottomNav_Params) {
        if (v17.active === undefined) {
            this.__active.set(TAB_DASHBOARD);
        }
        if (v17.tabs === undefined) {
            this.__tabs.set([
                new NavTab(TAB_DASHBOARD, '📊', '概览'),
                new NavTab(TAB_ASSIGNMENTS, '📝', '作业'),
                new NavTab(TAB_ALERTS, '⚠️', '预警')
            ]);
        }
        if (v17.onSelect !== undefined) {
            this.onSelect = v17.onSelect;
        }
    }
    updateStateVars(u17: BottomNav_Params) {
        this.__active.reset(u17.active);
        this.__tabs.reset(u17.tabs);
    }
    purgeVariableDependenciesOnElmtId(t17) {
        this.__active.purgeDependencyOnElmtId(t17);
        this.__tabs.purgeDependencyOnElmtId(t17);
    }
    aboutToBeDeleted() {
        this.__active.aboutToBeDeleted();
        this.__tabs.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __active: SynchedPropertySimpleOneWayPU<string>;
    get active() {
        return this.__active.get();
    }
    set active(s17: string) {
        this.__active.set(s17);
    }
    private __tabs: SynchedPropertySimpleOneWayPU<NavTab[]>;
    get tabs() {
        return this.__tabs.get();
    }
    set tabs(r17: NavTab[]) {
        this.__tabs.set(r17);
    }
    private onSelect?: (key: string) => void;
    initialRender() {
        this.observeComponentCreation2((p17, q17) => {
            Row.create();
            Row.width('100%');
            Row.backgroundColor(Skeleton.PANEL);
            Row.border({ width: { top: 1 }, color: Skeleton.BORDER });
        }, Row);
        this.observeComponentCreation2((d17, e17) => {
            ForEach.create();
            const f17 = h17 => {
                const i17 = h17;
                this.observeComponentCreation2((n17, o17) => {
                    Column.create({ space: 2 });
                    Column.layoutWeight(1);
                    Column.padding({ top: Space.S2, bottom: Space.S3 });
                    Column.alignItems(HorizontalAlign.Center);
                    Column.onClick(() => {
                        if (this.onSelect) {
                            this.onSelect(i17.key);
                        }
                    });
                    Column.opacity(i17.key === this.active ? 1.0 : 0.55);
                }, Column);
                this.observeComponentCreation2((l17, m17) => {
                    Text.create(i17.icon);
                    Text.fontSize(TypeScale.TITLE_MD);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((j17, k17) => {
                    Text.create(i17.label);
                    Text.fontSize(TypeScale.LABEL_SM);
                }, Text);
                Text.pop();
                Column.pop();
            };
            this.forEachUpdateFunction(d17, this.tabs, f17, (g17: NavTab) => g17.key, false, false);
        }, ForEach);
        ForEach.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(c17: Object): void {
    }
}
