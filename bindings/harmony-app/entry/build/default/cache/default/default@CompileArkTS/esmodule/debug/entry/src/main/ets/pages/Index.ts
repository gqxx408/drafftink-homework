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
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__pathStack = new ObservedPropertyObjectPU(new NavPathStack(), this, "pathStack");
        this.addProvidedVar("pathStack", this.__pathStack, false);
        this.__tab = new ObservedPropertySimplePU(TAB_DASHBOARD, this, "tab");
        this.tabs = [
            new NavTab(TAB_DASHBOARD, '📊', '概览'),
            new NavTab(TAB_ASSIGNMENTS, '📝', '作业'),
            new NavTab(TAB_ALERTS, '⚠️', '预警')
        ];
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: Index_Params) {
        if (params.pathStack !== undefined) {
            this.pathStack = params.pathStack;
        }
        if (params.tab !== undefined) {
            this.tab = params.tab;
        }
        if (params.tabs !== undefined) {
            this.tabs = params.tabs;
        }
    }
    updateStateVars(params: Index_Params) {
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__pathStack.purgeDependencyOnElmtId(rmElmtId);
        this.__tab.purgeDependencyOnElmtId(rmElmtId);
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
    set pathStack(newValue: NavPathStack) {
        this.__pathStack.set(newValue);
    }
    /** 当前 Tab；首启时由 hasAnyClass() 决定是 setup 还是 dashboard */
    private __tab: ObservedPropertySimplePU<string>;
    get tab() {
        return this.__tab.get();
    }
    set tab(newValue: string) {
        this.__tab.set(newValue);
    }
    private tabs: NavTab[];
    aboutToAppear() {
        // 首启分流：库里有班 → Dashboard；空库 → Setup 建班导学生。
        // ⚠️ 这里失败不抛：catch 后回落 Setup（让用户手工建班），比白屏好。
        try {
            this.tab = hasAnyClass() ? TAB_DASHBOARD : TAB_SETUP;
        }
        catch (e) {
            console.error(`[homework] 首启探测失败，回落 Setup：${e}`);
            this.tab = TAB_SETUP;
        }
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create();
            Column.width('100%');
            Column.height('100%');
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Navigation.create(this.pathStack, { moduleName: "entry", pagePath: "entry/src/main/ets/pages/Index", isUserCreateStack: true });
            Navigation.navDestination({ builder: this.PageMap.bind(this) });
            Navigation.hideTitleBar(true);
            Navigation.mode(NavigationMode.Auto);
            Navigation.width('100%');
            Navigation.layoutWeight(1);
        }, Navigation);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 当前 Tab 的内容（详情页会压在它上面） ──
            Stack.create();
            // ── 当前 Tab 的内容（详情页会压在它上面） ──
            Stack.width('100%');
            // ── 当前 Tab 的内容（详情页会压在它上面） ──
            Stack.height('100%');
        }, Stack);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (this.tab === TAB_SETUP) {
                this.ifElseBranchUpdateFunction(0, () => {
                    {
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            if (isInitialRender) {
                                let componentCall = new SetupPage(this, { onDone: () => { this.tab = TAB_DASHBOARD; } }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 57, col: 13 });
                                ViewPU.create(componentCall);
                                let paramsLambda = () => {
                                    return {
                                        onDone: () => { this.tab = TAB_DASHBOARD; }
                                    };
                                };
                                componentCall.paramsGenerator_ = paramsLambda;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(elmtId, {});
                            }
                        }, { name: "SetupPage" });
                    }
                });
            }
            else if (this.tab === TAB_ASSIGNMENTS) {
                this.ifElseBranchUpdateFunction(1, () => {
                    {
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            if (isInitialRender) {
                                let componentCall = new AssignmentListPage(this, {}, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 59, col: 13 });
                                ViewPU.create(componentCall);
                                let paramsLambda = () => {
                                    return {};
                                };
                                componentCall.paramsGenerator_ = paramsLambda;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(elmtId, {});
                            }
                        }, { name: "AssignmentListPage" });
                    }
                });
            }
            else if (this.tab === TAB_ALERTS) {
                this.ifElseBranchUpdateFunction(2, () => {
                    {
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            if (isInitialRender) {
                                let componentCall = new AlertsPage(this, {}, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 61, col: 13 });
                                ViewPU.create(componentCall);
                                let paramsLambda = () => {
                                    return {};
                                };
                                componentCall.paramsGenerator_ = paramsLambda;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(elmtId, {});
                            }
                        }, { name: "AlertsPage" });
                    }
                });
            }
            else {
                this.ifElseBranchUpdateFunction(3, () => {
                    {
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            if (isInitialRender) {
                                let componentCall = new DashboardPage(this, {
                                    onOpenAssignments: () => { this.tab = TAB_ASSIGNMENTS; }
                                }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 63, col: 13 });
                                ViewPU.create(componentCall);
                                let paramsLambda = () => {
                                    return {
                                        onOpenAssignments: () => { this.tab = TAB_ASSIGNMENTS; }
                                    };
                                };
                                componentCall.paramsGenerator_ = paramsLambda;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(elmtId, {});
                            }
                        }, { name: "DashboardPage" });
                    }
                });
            }
        }, If);
        If.pop();
        // ── 当前 Tab 的内容（详情页会压在它上面） ──
        Stack.pop();
        Navigation.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            // Setup 页不显示底部 Tab（还没数据，切过去没意义）
            if (this.tab !== TAB_SETUP) {
                this.ifElseBranchUpdateFunction(0, () => {
                    {
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            if (isInitialRender) {
                                let componentCall = new BottomNav(this, {
                                    active: this.tab,
                                    tabs: this.tabs,
                                    onSelect: (key: string) => { this.tab = key; }
                                }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 79, col: 9 });
                                ViewPU.create(componentCall);
                                let paramsLambda = () => {
                                    return {
                                        active: this.tab,
                                        tabs: this.tabs,
                                        onSelect: (key: string) => { this.tab = key; }
                                    };
                                };
                                componentCall.paramsGenerator_ = paramsLambda;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(elmtId, {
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
    /**
     * navDestination 注册表：按路由名渲染对应页面。
     *
     * ⚠️ 详情页必须包在 `NavDestination` 里（子页面根组件的要求）；
     * 入参经 `Nav.ets` 的 takeAssignmentId/takeStudentId 传递。
     */
    private PageMap(name: string, parent = null) {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (name === ROUTE_ASSIGNMENT_DETAIL) {
                this.ifElseBranchUpdateFunction(0, () => {
                    {
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            if (isInitialRender) {
                                let componentCall = new AssignmentDetailPage(this, {}, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 100, col: 7 });
                                ViewPU.create(componentCall);
                                let paramsLambda = () => {
                                    return {};
                                };
                                componentCall.paramsGenerator_ = paramsLambda;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(elmtId, {});
                            }
                        }, { name: "AssignmentDetailPage" });
                    }
                });
            }
            else if (name === ROUTE_STUDENT_DETAIL) {
                this.ifElseBranchUpdateFunction(1, () => {
                    {
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            if (isInitialRender) {
                                let componentCall = new StudentDetailPage(this, {}, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Index.ets", line: 102, col: 7 });
                                ViewPU.create(componentCall);
                                let paramsLambda = () => {
                                    return {};
                                };
                                componentCall.paramsGenerator_ = paramsLambda;
                            }
                            else {
                                this.updateStateVarsOfChildByElmtId(elmtId, {});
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
    static getEntryName(): string {
        return "Index";
    }
}
registerNamedRoute(() => new Index(undefined, {}), "", { bundleName: "com.drafftink.homework", moduleName: "entry", pagePath: "pages/Index", pageFullPath: "entry/src/main/ets/pages/Index", integratedHsp: "false", moduleType: "followWithHap" });
