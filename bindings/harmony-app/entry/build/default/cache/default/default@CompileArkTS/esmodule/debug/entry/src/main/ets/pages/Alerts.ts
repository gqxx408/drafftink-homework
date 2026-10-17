if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface Alerts_Params {
    all?: AlertItem[];
    filter?: AlertFilter;
}
import { Skeleton, Space } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { AlertItem, AlertFilter } from '../common/Models';
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { repo, filterAlerts, openAlertCount, ackedAlertCount } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { TopBar, BottomNav, ROUTE_ALERTS } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { FilterTab } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { SummaryCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
import { AlertCard } from "@bundle:com.drafftink.homework/entry/ets/components/Cards";
class Alerts extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__all = new ObservedPropertyObjectPU([], this, "all");
        this.__filter = new ObservedPropertySimplePU('all', this, "filter");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: Alerts_Params) {
        if (params.all !== undefined) {
            this.all = params.all;
        }
        if (params.filter !== undefined) {
            this.filter = params.filter;
        }
    }
    updateStateVars(params: Alerts_Params) {
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__all.purgeDependencyOnElmtId(rmElmtId);
        this.__filter.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__all.aboutToBeDeleted();
        this.__filter.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __all: ObservedPropertyObjectPU<AlertItem[]>;
    get all() {
        return this.__all.get();
    }
    set all(newValue: AlertItem[]) {
        this.__all.set(newValue);
    }
    private __filter: ObservedPropertySimplePU<AlertFilter>;
    get filter() {
        return this.__filter.get();
    }
    set filter(newValue: AlertFilter) {
        this.__filter.set(newValue);
    }
    aboutToAppear() {
        this.all = repo().getAlerts(classId());
    }
    private view(): AlertItem[] {
        return filterAlerts(this.all, this.filter);
    }
    private countOf(f: AlertFilter): number {
        return filterAlerts(this.all, f).length;
    }
    private countSeverity(s: string): number {
        let n = 0;
        this.all.forEach((a: AlertItem) => {
            if (a.severity === s && a.status === 'Open') {
                n++;
            }
        });
        return n;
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
                        title: '预警中心',
                        subtitle: `共 ${openAlertCount(this.all)} 条待处理`
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 47, col: 7 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: '预警中心',
                            subtitle: `共 ${openAlertCount(this.all)} 条待处理`
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: '预警中心',
                        subtitle: `共 ${openAlertCount(this.all)} 条待处理`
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
            Column.create({ space: Space.S4 });
            Column.width('100%');
            Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 按类别汇总 ── */
            Row.create({ space: Space.S3 });
            /* ── 按类别汇总 ── */
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '提交问题', value: `${this.countOf('missing')}`,
                        subtext: '未交 / 补交'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 56, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '提交问题',
                            value: `${this.countOf('missing')}`,
                            subtext: '未交 / 补交'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '提交问题', value: `${this.countOf('missing')}`,
                        subtext: '未交 / 补交'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '订正问题', value: `${this.countOf('pending')}`,
                        subtext: '待订 / 二订'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 60, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '订正问题',
                            value: `${this.countOf('pending')}`,
                            subtext: '待订 / 二订'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '订正问题', value: `${this.countOf('pending')}`,
                        subtext: '待订 / 二订'
                    });
                }
            }, { name: "SummaryCard" });
        }
        /* ── 按类别汇总 ── */
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 按严重度汇总（待处理口径） ── */
            Row.create({ space: Space.S3 });
            /* ── 按严重度汇总（待处理口径） ── */
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '待处理', value: `${openAlertCount(this.all)}`,
                        subtext: '全部', accent: 'accent'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 69, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '待处理',
                            value: `${openAlertCount(this.all)}`,
                            subtext: '全部',
                            accent: 'accent'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '待处理', value: `${openAlertCount(this.all)}`,
                        subtext: '全部', accent: 'accent'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '🔴 紧急', value: `${this.countSeverity('High')}`,
                        subtext: '', accent: 'urgent'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 73, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '🔴 紧急',
                            value: `${this.countSeverity('High')}`,
                            subtext: '',
                            accent: 'urgent'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '🔴 紧急', value: `${this.countSeverity('High')}`,
                        subtext: '', accent: 'urgent'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '🟠 预警', value: `${this.countSeverity('Medium')}`,
                        subtext: '', accent: 'warn'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 77, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '🟠 预警',
                            value: `${this.countSeverity('Medium')}`,
                            subtext: '',
                            accent: 'warn'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '🟠 预警', value: `${this.countSeverity('Medium')}`,
                        subtext: '', accent: 'warn'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '已处理', value: `${ackedAlertCount(this.all)}`,
                        subtext: '', accent: 'ok'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 81, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '已处理',
                            value: `${ackedAlertCount(this.all)}`,
                            subtext: '',
                            accent: 'ok'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '已处理', value: `${ackedAlertCount(this.all)}`,
                        subtext: '', accent: 'ok'
                    });
                }
            }, { name: "SummaryCard" });
        }
        /* ── 按严重度汇总（待处理口径） ── */
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 筛选页签 ── */
            Row.create({ space: Space.S2 });
            /* ── 筛选页签 ── */
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new FilterTab(this, {
                        label: '全部', count: this.countOf('all'),
                        active: this.filter === 'all', onTap: () => this.filter = 'all'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 90, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '全部',
                            count: this.countOf('all'),
                            active: this.filter === 'all',
                            onTap: () => this.filter = 'all'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '全部', count: this.countOf('all'),
                        active: this.filter === 'all'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new FilterTab(this, {
                        label: '提交问题', count: this.countOf('missing'),
                        active: this.filter === 'missing', onTap: () => this.filter = 'missing'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 94, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '提交问题',
                            count: this.countOf('missing'),
                            active: this.filter === 'missing',
                            onTap: () => this.filter = 'missing'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '提交问题', count: this.countOf('missing'),
                        active: this.filter === 'missing'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new FilterTab(this, {
                        label: '订正问题', count: this.countOf('pending'),
                        active: this.filter === 'pending', onTap: () => this.filter = 'pending'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 98, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '订正问题',
                            count: this.countOf('pending'),
                            active: this.filter === 'pending',
                            onTap: () => this.filter = 'pending'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '订正问题', count: this.countOf('pending'),
                        active: this.filter === 'pending'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new FilterTab(this, {
                        label: '成绩波动', count: this.countOf('fluctuate'),
                        active: this.filter === 'fluctuate', onTap: () => this.filter = 'fluctuate'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 102, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '成绩波动',
                            count: this.countOf('fluctuate'),
                            active: this.filter === 'fluctuate',
                            onTap: () => this.filter = 'fluctuate'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '成绩波动', count: this.countOf('fluctuate'),
                        active: this.filter === 'fluctuate'
                    });
                }
            }, { name: "FilterTab" });
        }
        /* ── 筛选页签 ── */
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 预警卡列表 ── */
            Column.create({ space: Space.S3 });
            /* ── 预警卡列表 ── */
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            ForEach.create();
            const forEachItemGenFunction = _item => {
                const a = _item;
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new AlertCard(this, { item: a }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 112, col: 15 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    item: a
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                item: a
                            });
                        }
                    }, { name: "AlertCard" });
                }
            };
            this.forEachUpdateFunction(elmtId, this.view(), forEachItemGenFunction, (a: AlertItem) => a.warningId, false, false);
        }, ForEach);
        ForEach.pop();
        /* ── 预警卡列表 ── */
        Column.pop();
        Column.pop();
        Scroll.pop();
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new BottomNav(this, { active: ROUTE_ALERTS }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 124, col: 7 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            active: ROUTE_ALERTS
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        active: ROUTE_ALERTS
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
        return "Alerts";
    }
}
registerNamedRoute(() => new Alerts(undefined, {}), "", { bundleName: "com.drafftink.homework", moduleName: "entry", pagePath: "pages/Alerts", pageFullPath: "entry/src/main/ets/pages/Alerts", integratedHsp: "false", moduleType: "followWithHap" });
