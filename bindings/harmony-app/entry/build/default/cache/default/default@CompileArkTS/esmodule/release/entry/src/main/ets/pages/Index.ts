if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface Index_Params {
    pathStack?: NavPathStack;
    tab?: string;
    tabs?: NavTab[];
}
import { Skeleton } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { hasAnyClass } from "@bundle:com.drafftink.homework/entry/ets/common/Bootstrap";
import { TAB_DASHBOARD, TAB_ASSIGNMENTS, TAB_ALERTS, TAB_SETUP, ROUTE_ASSIGNMENT_DETAIL, ROUTE_STUDENT_DETAIL } from "@bundle:com.drafftink.homework/entry/ets/common/Nav";
import { BottomNav, NavTab } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { DashboardPage } from "@bundle:com.drafftink.homework/entry/ets/pages/Dashboard";
import { AssignmentListPage } from "@bundle:com.drafftink.homework/entry/ets/pages/AssignmentList";
import { AlertsPage } from "@bundle:com.drafftink.homework/entry/ets/pages/Alerts";
import { SetupPage } from "@bundle:com.drafftink.homework/entry/ets/pages/Setup";
import { AssignmentDetailPage } from "@bundle:com.drafftink.homework/entry/ets/pages/AssignmentDetail";
import { StudentDetailPage } from "@bundle:com.drafftink.homework/entry/ets/pages/StudentDetail";
class Index extends ViewPU {
    constructor(z40, a41, b41, c41 = -1, d41 = undefined, e41) {
        super(z40, b41, c41, e41);
        if (typeof d41 === "function") {
            this.paramsGenerator_ = d41;
        }
        this.__pathStack = new ObservedPropertyObjectPU(new NavPathStack(), this, "pathStack");
        this.addProvidedVar("pathStack", this.__pathStack, false);
        this.__tab = new ObservedPropertySimplePU(TAB_DASHBOARD, this, "tab");
        this.tabs = [
            new NavTab(TAB_DASHBOARD, '📊', '概览'),
            new NavTab(TAB_ASSIGNMENTS, '📝', '作业'),
            new NavTab(TAB_ALERTS, '⚠️', '预警')
        ];
        this.setInitiallyProvidedValue(a41);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(y40: Index_Params) {
        if (y40.pathStack !== undefined) {
            this.pathStack = y40.pathStack;
        }
        if (y40.tab !== undefined) {
            this.tab = y40.tab;
        }
        if (y40.tabs !== undefined) {
            this.tabs = y40.tabs;
        }
    }
    updateStateVars(x40: Index_Params) {
    }
    purgeVariableDependenciesOnElmtId(w40) {
        this.__pathStack.purgeDependencyOnElmtId(w40);
        this.__tab.purgeDependencyOnElmtId(w40);
    }
    aboutToBeDeleted() {
        this.__pathStack.aboutToBeDeleted();
        this.__tab.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __pathStack: ObservedPropertyObjectPU<NavPathStack>;
    get pathStack() {
        return this.__pathStack.get();
    }
    set pathStack(v40: NavPathStack) {
        this.__pathStack.set(v40);
    }
    private __tab: ObservedPropertySimplePU<string>;
    get tab() {
        return this.__tab.get();
    }
    set tab(u40: string) {
        this.__tab.set(u40);
    }
    private tabs: NavTab[];
    aboutToAppear() {
        try {
            this.tab = hasAnyClass() ? TAB_DASHBOARD : TAB_SETUP;
        }
        catch (t40) {
            console.error(`[homework] 首启探测失败，回落 Setup：${t40}`);
            this.tab = TAB_SETUP;
        }
    }
    initialRender() {
        this.observeComponentCreation2((r40, s40) => {
            Column.create();
            Column.width('100%');
            Column.height('100%');
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        this.observeComponentCreation2((p40, q40) => {
            Navigation.create(this.pathStack, { moduleName: "entry", pagePath: "entry/src/main/ets/pages/Index", isUserCreateStack: true });
            Navigation.navDestination({ builder: this.PageMap.bind(this) });
            Navigation.hideTitleBar(true);
            Navigation.mode(NavigationMode.Auto);
            Navigation.width('100%');
            Navigation.layoutWeight(1);
        }, Navigation);
        this.observeComponentCreation2((n40, o40) => {
            Stack.create();
            Stack.width('100%');
            Stack.height('100%');
        }, Stack);
        this.observeComponentCreation2((v39, w39) => {
            If.create();
            if (this.tab === TAB_SETUP) {
                this.ifElseBranchUpdateFunction(0, () => {
                    {
                        this.observeComponentCreation2((j40, k40) => {
                            if (k40) {
                                let l40 = new SetupPage(this, { onDone: () => { this.tab = TAB_DASHBOARD; } }, undefined, j40, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 57, col: 13 });
                                ViewPU.create(l40);
                                let m40 = () => {
                                    return {
                                        onDone: () => { this.tab = TAB_DASHBOARD; }
                                    };
                                };
                                l40.paramsGenerator_ = m40;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(j40, {});
                            }
                        }, { name: "SetupPage" });
                    }
                });
            }
            else if (this.tab === TAB_ASSIGNMENTS) {
                this.ifElseBranchUpdateFunction(1, () => {
                    {
                        this.observeComponentCreation2((f40, g40) => {
                            if (g40) {
                                let h40 = new AssignmentListPage(this, {}, undefined, f40, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 59, col: 13 });
                                ViewPU.create(h40);
                                let i40 = () => {
                                    return {};
                                };
                                h40.paramsGenerator_ = i40;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(f40, {});
                            }
                        }, { name: "AssignmentListPage" });
                    }
                });
            }
            else if (this.tab === TAB_ALERTS) {
                this.ifElseBranchUpdateFunction(2, () => {
                    {
                        this.observeComponentCreation2((b40, c40) => {
                            if (c40) {
                                let d40 = new AlertsPage(this, {}, undefined, b40, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 61, col: 13 });
                                ViewPU.create(d40);
                                let e40 = () => {
                                    return {};
                                };
                                d40.paramsGenerator_ = e40;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(b40, {});
                            }
                        }, { name: "AlertsPage" });
                    }
                });
            }
            else {
                this.ifElseBranchUpdateFunction(3, () => {
                    {
                        this.observeComponentCreation2((x39, y39) => {
                            if (y39) {
                                let z39 = new DashboardPage(this, {
                                    onOpenAssignments: () => { this.tab = TAB_ASSIGNMENTS; }
                                }, undefined, x39, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 63, col: 13 });
                                ViewPU.create(z39);
                                let a40 = () => {
                                    return {
                                        onOpenAssignments: () => { this.tab = TAB_ASSIGNMENTS; }
                                    };
                                };
                                z39.paramsGenerator_ = a40;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(x39, {});
                            }
                        }, { name: "DashboardPage" });
                    }
                });
            }
        }, If);
        If.pop();
        Stack.pop();
        Navigation.pop();
        this.observeComponentCreation2((n39, o39) => {
            If.create();
            if (this.tab !== TAB_SETUP) {
                this.ifElseBranchUpdateFunction(0, () => {
                    {
                        this.observeComponentCreation2((p39, q39) => {
                            if (q39) {
                                let r39 = new BottomNav(this, {
                                    active: this.tab,
                                    tabs: this.tabs,
                                    onSelect: (u39: string) => { this.tab = u39; }
                                }, undefined, p39, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 79, col: 9 });
                                ViewPU.create(r39);
                                let s39 = () => {
                                    return {
                                        active: this.tab,
                                        tabs: this.tabs,
                                        onSelect: (t39: string) => { this.tab = t39; }
                                    };
                                };
                                r39.paramsGenerator_ = s39;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(p39, {
                                    active: this.tab,
                                    tabs: this.tabs
                                });
                            }
                        }, { name: "BottomNav" });
                    }
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                });
            }
        }, If);
        If.pop();
        Column.pop();
    }
    private PageMap(b39: string, c39 = null) {
        this.observeComponentCreation2((d39, e39) => {
            If.create();
            if (b39 === ROUTE_ASSIGNMENT_DETAIL) {
                this.ifElseBranchUpdateFunction(0, () => {
                    {
                        this.observeComponentCreation2((j39, k39) => {
                            if (k39) {
                                let l39 = new AssignmentDetailPage(this, {}, undefined, j39, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 100, col: 7 });
                                ViewPU.create(l39);
                                let m39 = () => {
                                    return {};
                                };
                                l39.paramsGenerator_ = m39;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(j39, {});
                            }
                        }, { name: "AssignmentDetailPage" });
                    }
                });
            }
            else if (b39 === ROUTE_STUDENT_DETAIL) {
                this.ifElseBranchUpdateFunction(1, () => {
                    {
                        this.observeComponentCreation2((f39, g39) => {
                            if (g39) {
                                let h39 = new StudentDetailPage(this, {}, undefined, f39, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 102, col: 7 });
                                ViewPU.create(h39);
                                let i39 = () => {
                                    return {};
                                };
                                h39.paramsGenerator_ = i39;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(f39, {});
                            }
                        }, { name: "StudentDetailPage" });
                    }
                });
            }
            else {
                this.ifElseBranchUpdateFunction(2, () => {
                });
            }
        }, If);
        If.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(a39: Object): void {
    }
    static getEntryName(): string {
        return "Index";
    }
}
registerNamedRoute(() => new Index(undefined, {}), "", { bundleName: "com.drafftink.homework", moduleName: "entry", pagePath: "pages/Index", pageFullPath: "entry/src/main/ets/pages/Index", integratedHsp: "false", moduleType: "followWithHap" });
