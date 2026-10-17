if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface Dashboard_Params {
    overview?: ClassOverview;
    attention?: AlertItem[];
}
import router from "@ohos:router";
import { Skeleton, Space } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { emptyClassOverview } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import type { ClassOverview, AlertItem } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { repo, openAlertCount } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { TopBar, BottomNav, ROUTE_DASHBOARD, ROUTE_ASSIGNMENT_LIST } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { SectionHeader, StatCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
import { BarChart, CorrectionBars } from "@bundle:com.drafftink.homework/entry/ets/components/Charts";
import { StudentCard } from "@bundle:com.drafftink.homework/entry/ets/components/Cards";
class Dashboard extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__overview = new ObservedPropertyObjectPU(emptyClassOverview(), this, "overview");
        this.__attention = new ObservedPropertyObjectPU([], this, "attention");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: Dashboard_Params) {
        if (params.overview !== undefined) {
            this.overview = params.overview;
        }
        if (params.attention !== undefined) {
            this.attention = params.attention;
        }
    }
    updateStateVars(params: Dashboard_Params) {
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__overview.purgeDependencyOnElmtId(rmElmtId);
        this.__attention.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__overview.aboutToBeDeleted();
        this.__attention.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __overview: ObservedPropertyObjectPU<ClassOverview>;
    get overview() {
        return this.__overview.get();
    }
    set overview(newValue: ClassOverview) {
        this.__overview.set(newValue);
    }
    private __attention: ObservedPropertyObjectPU<AlertItem[]>;
    get attention() {
        return this.__attention.get();
    }
    set attention(newValue: AlertItem[]) {
        this.__attention.set(newValue);
    }
    aboutToAppear() {
        const r = repo();
        this.overview = r.getOverview(classId());
        // 「需要关注」= 未处理（Open）预警，按严重度降序
        this.attention = r.getAlerts(classId())
            .filter((a: AlertItem) => a.status === 'Open')
            .sort((a: AlertItem, b: AlertItem) => this.rank(a.severity) - this.rank(b.severity));
    }
    private rank(s: string): number {
        return s === 'High' ? 0 : (s === 'Medium' ? 1 : 2);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create();
            Column.width('100%');
            Column.height('100%');
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new TopBar(this, {
                        title: this.overview.className,
                        subtitle: `共${this.overview.studentCount}名学生 · 今日概览`,
                        badge: openAlertCount(repo().getAlerts(classId()))
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 39, col: 7 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: this.overview.className,
                            subtitle: `共${this.overview.studentCount}名学生 · 今日概览`,
                            badge: openAlertCount(repo().getAlerts(classId()))
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: this.overview.className,
                        subtitle: `共${this.overview.studentCount}名学生 · 今日概览`,
                        badge: openAlertCount(repo().getAlerts(classId()))
                    });
                }
            }, { name: "TopBar" });
        }
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Scroll.create();
            Scroll.layoutWeight(1);
            Scroll.scrollBar(BarState.Off);
            Scroll.backgroundColor(Skeleton.BG);
        }, Scroll);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S6 });
            Column.width('100%');
            Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 今日作业 ── */
            Column.create();
            /* ── 今日作业 ── */
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SectionHeader(this, {
                        title: '今日作业',
                        linkText: '查看全部',
                        onLink: () => router.replaceUrl({ url: ROUTE_ASSIGNMENT_LIST })
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 49, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: '今日作业',
                            linkText: '查看全部',
                            onLink: () => router.replaceUrl({ url: ROUTE_ASSIGNMENT_LIST })
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: '今日作业',
                        linkText: '查看全部'
                    });
                }
            }, { name: "SectionHeader" });
        }
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create({ space: Space.S3 });
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new StatCard(this, {
                        label: '作业次数',
                        value: `${this.overview.todayAssignmentCount}`,
                        subtext: `${this.overview.todayAssignmentCount}门学科`,
                        accent: 'muted'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 55, col: 15 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '作业次数',
                            value: `${this.overview.todayAssignmentCount}`,
                            subtext: `${this.overview.todayAssignmentCount}门学科`,
                            accent: 'muted'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '作业次数',
                        value: `${this.overview.todayAssignmentCount}`,
                        subtext: `${this.overview.todayAssignmentCount}门学科`,
                        accent: 'muted'
                    });
                }
            }, { name: "StatCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new StatCard(this, {
                        label: '已交',
                        value: `${this.overview.todaySubmitted}`,
                        subtext: `未交 ${this.overview.todayMissing} 人`,
                        accent: 'ok',
                        highlight: `${this.overview.todayMissing}`
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 61, col: 15 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '已交',
                            value: `${this.overview.todaySubmitted}`,
                            subtext: `未交 ${this.overview.todayMissing} 人`,
                            accent: 'ok',
                            highlight: `${this.overview.todayMissing}`
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '已交',
                        value: `${this.overview.todaySubmitted}`,
                        subtext: `未交 ${this.overview.todayMissing} 人`,
                        accent: 'ok',
                        highlight: `${this.overview.todayMissing}`
                    });
                }
            }, { name: "StatCard" });
        }
        Row.pop();
        /* ── 今日作业 ── */
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 订正追踪 ── */
            Column.create();
            /* ── 订正追踪 ── */
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SectionHeader(this, { title: '订正追踪' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 74, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: '订正追踪'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: '订正追踪'
                    });
                }
            }, { name: "SectionHeader" });
        }
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create({ space: Space.S3 });
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new StatCard(this, {
                        label: '待订正',
                        value: `${this.overview.pendingCorrection}`,
                        subtext: '',
                        accent: 'warn'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 76, col: 15 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '待订正',
                            value: `${this.overview.pendingCorrection}`,
                            subtext: '',
                            accent: 'warn'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '待订正',
                        value: `${this.overview.pendingCorrection}`,
                        subtext: '',
                        accent: 'warn'
                    });
                }
            }, { name: "StatCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new StatCard(this, {
                        label: '二次订正',
                        value: `${this.overview.reCorrection}`,
                        subtext: '需重点关注',
                        accent: 'urgent'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 82, col: 15 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '二次订正',
                            value: `${this.overview.reCorrection}`,
                            subtext: '需重点关注',
                            accent: 'urgent'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '二次订正',
                        value: `${this.overview.reCorrection}`,
                        subtext: '需重点关注',
                        accent: 'urgent'
                    });
                }
            }, { name: "StatCard" });
        }
        Row.pop();
        /* ── 订正追踪 ── */
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 本周提交率 ── */
            Column.create();
            /* ── 本周提交率 ── */
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SectionHeader(this, { title: '本周提交率' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 94, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: '本周提交率'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: '本周提交率'
                    });
                }
            }, { name: "SectionHeader" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new BarChart(this, { data: repo().getWeekRates(classId()) }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 95, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            data: repo().getWeekRates(classId())
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        data: repo().getWeekRates(classId())
                    });
                }
            }, { name: "BarChart" });
        }
        /* ── 本周提交率 ── */
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 订正概览 ── */
            Column.create();
            /* ── 订正概览 ── */
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SectionHeader(this, { title: '订正概览' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 101, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: '订正概览'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: '订正概览'
                    });
                }
            }, { name: "SectionHeader" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new CorrectionBars(this, { slices: repo().getCorrectionSlices(classId()) }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 102, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            slices: repo().getCorrectionSlices(classId())
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        slices: repo().getCorrectionSlices(classId())
                    });
                }
            }, { name: "CorrectionBars" });
        }
        /* ── 订正概览 ── */
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 需要关注 ── */
            Column.create();
            /* ── 需要关注 ── */
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SectionHeader(this, { title: '需要关注' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 108, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: '需要关注'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: '需要关注'
                    });
                }
            }, { name: "SectionHeader" });
        }
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S3 });
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            ForEach.create();
            const forEachItemGenFunction = _item => {
                const a = _item;
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new StudentCard(this, {
                                studentId: a.studentId,
                                name: a.studentName,
                                studentNumber: a.studentNumber,
                                reason: a.reason,
                                severity: a.severity
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 111, col: 17 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    studentId: a.studentId,
                                    name: a.studentName,
                                    studentNumber: a.studentNumber,
                                    reason: a.reason,
                                    severity: a.severity
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                studentId: a.studentId,
                                name: a.studentName,
                                studentNumber: a.studentNumber,
                                reason: a.reason,
                                severity: a.severity
                            });
                        }
                    }, { name: "StudentCard" });
                }
            };
            this.forEachUpdateFunction(elmtId, this.attention, forEachItemGenFunction, (a: AlertItem) => a.warningId, false, false);
        }, ForEach);
        ForEach.pop();
        Column.pop();
        /* ── 需要关注 ── */
        Column.pop();
        Column.pop();
        Scroll.pop();
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new BottomNav(this, { active: ROUTE_DASHBOARD }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 131, col: 7 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            active: ROUTE_DASHBOARD
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        active: ROUTE_DASHBOARD
                    });
                }
            }, { name: "BottomNav" });
        }
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
    static getEntryName(): string {
        return "Dashboard";
    }
}
registerNamedRoute(() => new Dashboard(undefined, {}), "", { bundleName: "com.drafftink.homework", moduleName: "entry", pagePath: "pages/Dashboard", pageFullPath: "entry/src/main/ets/pages/Dashboard", integratedHsp: "false", moduleType: "followWithHap" });
