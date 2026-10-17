if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface AssignmentList_Params {
    all?: AssignmentSummary[];
    filter?: AssignmentFilter;
}
import { Skeleton, Space } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { AssignmentSummary, AssignmentFilter } from '../common/Models';
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { repo, filterAssignments, ratio } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { TopBar, BottomNav, ROUTE_ASSIGNMENT_LIST } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { FilterTab } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { AssignmentCard } from "@bundle:com.drafftink.homework/entry/ets/components/Cards";
import { SummaryCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
class AssignmentList extends ViewPU {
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
    setInitiallyProvidedValue(params: AssignmentList_Params) {
        if (params.all !== undefined) {
            this.all = params.all;
        }
        if (params.filter !== undefined) {
            this.filter = params.filter;
        }
    }
    updateStateVars(params: AssignmentList_Params) {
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
    private __all: ObservedPropertyObjectPU<AssignmentSummary[]>;
    get all() {
        return this.__all.get();
    }
    set all(newValue: AssignmentSummary[]) {
        this.__all.set(newValue);
    }
    private __filter: ObservedPropertySimplePU<AssignmentFilter>;
    get filter() {
        return this.__filter.get();
    }
    set filter(newValue: AssignmentFilter) {
        this.__filter.set(newValue);
    }
    aboutToAppear() {
        this.all = repo().getAssignments(classId());
    }
    private view(): AssignmentSummary[] {
        return filterAssignments(this.all, this.filter);
    }
    /** 汇总三数：提交率 / 订正率 / 未交人次 */
    private submitRate(): number {
        let s = 0;
        let t = 0;
        this.all.forEach((a: AssignmentSummary) => {
            s += a.submitted;
            t += a.totalStudents;
        });
        return Math.round(ratio(s, t) * 100);
    }
    private correctionRate(): number {
        let d = 0;
        let t = 0;
        this.all.forEach((a: AssignmentSummary) => {
            d += a.correctionDone;
            t += a.submitted;
        });
        return Math.round(ratio(d, t) * 100);
    }
    private missingTotal(): number {
        let m = 0;
        this.all.forEach((a: AssignmentSummary) => { m += a.missing; });
        return m;
    }
    private countOf(f: AssignmentFilter): number {
        return filterAssignments(this.all, f).length;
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
                        title: '作业列表',
                        subtitle: `共 ${this.all.length} 次作业`,
                        showBack: true
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 64, col: 7 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            title: '作业列表',
                            subtitle: `共 ${this.all.length} 次作业`,
                            showBack: true
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        title: '作业列表',
                        subtitle: `共 ${this.all.length} 次作业`,
                        showBack: true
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
            /* ── 汇总三卡 ── */
            Row.create({ space: Space.S3 });
            /* ── 汇总三卡 ── */
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '提交率', value: `${this.submitRate()}%`,
                        subtext: '近两周', accent: 'ok'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 74, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '提交率',
                            value: `${this.submitRate()}%`,
                            subtext: '近两周',
                            accent: 'ok'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '提交率', value: `${this.submitRate()}%`,
                        subtext: '近两周', accent: 'ok'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '订正率', value: `${this.correctionRate()}%`,
                        subtext: '已订正/已交', accent: 'warn'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 78, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '订正率',
                            value: `${this.correctionRate()}%`,
                            subtext: '已订正/已交',
                            accent: 'warn'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '订正率', value: `${this.correctionRate()}%`,
                        subtext: '已订正/已交', accent: 'warn'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SummaryCard(this, {
                        label: '未交', value: `${this.missingTotal()}`,
                        subtext: '人次', accent: 'urgent'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 82, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '未交',
                            value: `${this.missingTotal()}`,
                            subtext: '人次',
                            accent: 'urgent'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '未交', value: `${this.missingTotal()}`,
                        subtext: '人次', accent: 'urgent'
                    });
                }
            }, { name: "SummaryCard" });
        }
        /* ── 汇总三卡 ── */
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
                        active: this.filter === 'all',
                        onTap: () => this.filter = 'all'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 91, col: 13 });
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
                        label: '有未交', count: this.countOf('missing'),
                        active: this.filter === 'missing',
                        onTap: () => this.filter = 'missing'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 96, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '有未交',
                            count: this.countOf('missing'),
                            active: this.filter === 'missing',
                            onTap: () => this.filter = 'missing'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '有未交', count: this.countOf('missing'),
                        active: this.filter === 'missing'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new FilterTab(this, {
                        label: '待订正', count: this.countOf('pending'),
                        active: this.filter === 'pending',
                        onTap: () => this.filter = 'pending'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 101, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '待订正',
                            count: this.countOf('pending'),
                            active: this.filter === 'pending',
                            onTap: () => this.filter = 'pending'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '待订正', count: this.countOf('pending'),
                        active: this.filter === 'pending'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new FilterTab(this, {
                        label: '二次订正', count: this.countOf('re'),
                        active: this.filter === 're',
                        onTap: () => this.filter = 're'
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 106, col: 13 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '二次订正',
                            count: this.countOf('re'),
                            active: this.filter === 're',
                            onTap: () => this.filter = 're'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '二次订正', count: this.countOf('re'),
                        active: this.filter === 're'
                    });
                }
            }, { name: "FilterTab" });
        }
        /* ── 筛选页签 ── */
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 作业卡列表 ── */
            Column.create({ space: Space.S3 });
            /* ── 作业卡列表 ── */
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            ForEach.create();
            const forEachItemGenFunction = _item => {
                const a = _item;
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new AssignmentCard(this, { data: a }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 117, col: 15 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    data: a
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                data: a
                            });
                        }
                    }, { name: "AssignmentCard" });
                }
            };
            this.forEachUpdateFunction(elmtId, this.view(), forEachItemGenFunction, (a: AssignmentSummary) => `${a.id}`, false, false);
        }, ForEach);
        ForEach.pop();
        /* ── 作业卡列表 ── */
        Column.pop();
        Column.pop();
        Scroll.pop();
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new BottomNav(this, { active: ROUTE_ASSIGNMENT_LIST }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 129, col: 7 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            active: ROUTE_ASSIGNMENT_LIST
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        active: ROUTE_ASSIGNMENT_LIST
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
        return "AssignmentList";
    }
}
registerNamedRoute(() => new AssignmentList(undefined, {}), "", { bundleName: "com.drafftink.homework", moduleName: "entry", pagePath: "pages/AssignmentList", pageFullPath: "entry/src/main/ets/pages/AssignmentList", integratedHsp: "false", moduleType: "followWithHap" });
