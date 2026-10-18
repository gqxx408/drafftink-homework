if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface AlertsPage_Params {
    all?: AlertItem[];
    filter?: AlertFilter;
}
import { Skeleton, Space } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { AlertItem, AlertFilter } from '../common/Models';
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { repo, filterAlerts, openAlertCount, ackedAlertCount } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { TopBar } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { FilterTab } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { SummaryCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
import { AlertCard } from "@bundle:com.drafftink.homework/entry/ets/components/Cards";
export class AlertsPage extends ViewPU {
    constructor(d29, e29, f29, g29 = -1, h29 = undefined, i29) {
        super(d29, f29, g29, i29);
        if (typeof h29 === "function") {
            this.paramsGenerator_ = h29;
        }
        this.__all = new ObservedPropertyObjectPU([], this, "all");
        this.__filter = new ObservedPropertySimplePU('all', this, "filter");
        this.setInitiallyProvidedValue(e29);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(c29: AlertsPage_Params) {
        if (c29.all !== undefined) {
            this.all = c29.all;
        }
        if (c29.filter !== undefined) {
            this.filter = c29.filter;
        }
    }
    updateStateVars(b29: AlertsPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(a29) {
        this.__all.purgeDependencyOnElmtId(a29);
        this.__filter.purgeDependencyOnElmtId(a29);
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
    set all(z28: AlertItem[]) {
        this.__all.set(z28);
    }
    private __filter: ObservedPropertySimplePU<AlertFilter>;
    get filter() {
        return this.__filter.get();
    }
    set filter(y28: AlertFilter) {
        this.__filter.set(y28);
    }
    aboutToAppear() {
        this.all = repo().getAlerts(classId());
    }
    private view(): AlertItem[] {
        return filterAlerts(this.all, this.filter);
    }
    private countOf(x28: AlertFilter): number {
        return filterAlerts(this.all, x28).length;
    }
    private countSeverity(u28: string): number {
        let v28 = 0;
        this.all.forEach((w28: AlertItem) => {
            if (w28.severity === u28 && w28.status === 'Open') {
                v28++;
            }
        });
        return v28;
    }
    initialRender() {
        this.observeComponentCreation2((s28, t28) => {
            Column.create();
            Column.width('100%');
            Column.height('100%');
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        {
            this.observeComponentCreation2((o28, p28) => {
                if (p28) {
                    let q28 = new TopBar(this, {
                        title: '预警中心',
                        subtitle: `共 ${openAlertCount(this.all)} 条待处理`
                    }, undefined, o28, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 50, col: 7 });
                    ViewPU.create(q28);
                    let r28 = () => {
                        return {
                            title: '预警中心',
                            subtitle: `共 ${openAlertCount(this.all)} 条待处理`
                        };
                    };
                    q28.paramsGenerator_ = r28;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(o28, {
                        title: '预警中心',
                        subtitle: `共 ${openAlertCount(this.all)} 条待处理`
                    });
                }
            }, { name: "TopBar" });
        }
        this.observeComponentCreation2((m28, n28) => {
            Scroll.create();
            Scroll.layoutWeight(1);
            Scroll.scrollBar(BarState.Off);
            Scroll.backgroundColor(Skeleton.BG);
        }, Scroll);
        this.observeComponentCreation2((k28, l28) => {
            Column.create({ space: Space.S4 });
            Column.width('100%');
            Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
        }, Column);
        this.observeComponentCreation2((i28, j28) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((e28, f28) => {
                if (f28) {
                    let g28 = new SummaryCard(this, {
                        label: '提交问题', value: `${this.countOf('missing')}`,
                        subtext: '未交 / 补交'
                    }, undefined, e28, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 59, col: 13 });
                    ViewPU.create(g28);
                    let h28 = () => {
                        return {
                            label: '提交问题',
                            value: `${this.countOf('missing')}`,
                            subtext: '未交 / 补交'
                        };
                    };
                    g28.paramsGenerator_ = h28;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(e28, {
                        label: '提交问题', value: `${this.countOf('missing')}`,
                        subtext: '未交 / 补交'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((a28, b28) => {
                if (b28) {
                    let c28 = new SummaryCard(this, {
                        label: '订正问题', value: `${this.countOf('pending')}`,
                        subtext: '待订 / 二订'
                    }, undefined, a28, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 63, col: 13 });
                    ViewPU.create(c28);
                    let d28 = () => {
                        return {
                            label: '订正问题',
                            value: `${this.countOf('pending')}`,
                            subtext: '待订 / 二订'
                        };
                    };
                    c28.paramsGenerator_ = d28;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(a28, {
                        label: '订正问题', value: `${this.countOf('pending')}`,
                        subtext: '待订 / 二订'
                    });
                }
            }, { name: "SummaryCard" });
        }
        Row.pop();
        this.observeComponentCreation2((y27, z27) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((u27, v27) => {
                if (v27) {
                    let w27 = new SummaryCard(this, {
                        label: '待处理', value: `${openAlertCount(this.all)}`,
                        subtext: '全部', accent: 'accent'
                    }, undefined, u27, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 72, col: 13 });
                    ViewPU.create(w27);
                    let x27 = () => {
                        return {
                            label: '待处理',
                            value: `${openAlertCount(this.all)}`,
                            subtext: '全部',
                            accent: 'accent'
                        };
                    };
                    w27.paramsGenerator_ = x27;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(u27, {
                        label: '待处理', value: `${openAlertCount(this.all)}`,
                        subtext: '全部', accent: 'accent'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((q27, r27) => {
                if (r27) {
                    let s27 = new SummaryCard(this, {
                        label: '🔴 紧急', value: `${this.countSeverity('High')}`,
                        subtext: '', accent: 'urgent'
                    }, undefined, q27, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 76, col: 13 });
                    ViewPU.create(s27);
                    let t27 = () => {
                        return {
                            label: '🔴 紧急',
                            value: `${this.countSeverity('High')}`,
                            subtext: '',
                            accent: 'urgent'
                        };
                    };
                    s27.paramsGenerator_ = t27;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(q27, {
                        label: '🔴 紧急', value: `${this.countSeverity('High')}`,
                        subtext: '', accent: 'urgent'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((m27, n27) => {
                if (n27) {
                    let o27 = new SummaryCard(this, {
                        label: '🟠 预警', value: `${this.countSeverity('Medium')}`,
                        subtext: '', accent: 'warn'
                    }, undefined, m27, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 80, col: 13 });
                    ViewPU.create(o27);
                    let p27 = () => {
                        return {
                            label: '🟠 预警',
                            value: `${this.countSeverity('Medium')}`,
                            subtext: '',
                            accent: 'warn'
                        };
                    };
                    o27.paramsGenerator_ = p27;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(m27, {
                        label: '🟠 预警', value: `${this.countSeverity('Medium')}`,
                        subtext: '', accent: 'warn'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((i27, j27) => {
                if (j27) {
                    let k27 = new SummaryCard(this, {
                        label: '已处理', value: `${ackedAlertCount(this.all)}`,
                        subtext: '', accent: 'ok'
                    }, undefined, i27, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 84, col: 13 });
                    ViewPU.create(k27);
                    let l27 = () => {
                        return {
                            label: '已处理',
                            value: `${ackedAlertCount(this.all)}`,
                            subtext: '',
                            accent: 'ok'
                        };
                    };
                    k27.paramsGenerator_ = l27;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(i27, {
                        label: '已处理', value: `${ackedAlertCount(this.all)}`,
                        subtext: '', accent: 'ok'
                    });
                }
            }, { name: "SummaryCard" });
        }
        Row.pop();
        this.observeComponentCreation2((g27, h27) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((c27, d27) => {
                if (d27) {
                    let e27 = new FilterTab(this, {
                        label: '全部', count: this.countOf('all'),
                        active: this.filter === 'all', onTap: () => this.filter = 'all'
                    }, undefined, c27, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 93, col: 13 });
                    ViewPU.create(e27);
                    let f27 = () => {
                        return {
                            label: '全部',
                            count: this.countOf('all'),
                            active: this.filter === 'all',
                            onTap: () => this.filter = 'all'
                        };
                    };
                    e27.paramsGenerator_ = f27;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(c27, {
                        label: '全部', count: this.countOf('all'),
                        active: this.filter === 'all'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((y26, z26) => {
                if (z26) {
                    let a27 = new FilterTab(this, {
                        label: '提交问题', count: this.countOf('missing'),
                        active: this.filter === 'missing', onTap: () => this.filter = 'missing'
                    }, undefined, y26, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 97, col: 13 });
                    ViewPU.create(a27);
                    let b27 = () => {
                        return {
                            label: '提交问题',
                            count: this.countOf('missing'),
                            active: this.filter === 'missing',
                            onTap: () => this.filter = 'missing'
                        };
                    };
                    a27.paramsGenerator_ = b27;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(y26, {
                        label: '提交问题', count: this.countOf('missing'),
                        active: this.filter === 'missing'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((u26, v26) => {
                if (v26) {
                    let w26 = new FilterTab(this, {
                        label: '订正问题', count: this.countOf('pending'),
                        active: this.filter === 'pending', onTap: () => this.filter = 'pending'
                    }, undefined, u26, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 101, col: 13 });
                    ViewPU.create(w26);
                    let x26 = () => {
                        return {
                            label: '订正问题',
                            count: this.countOf('pending'),
                            active: this.filter === 'pending',
                            onTap: () => this.filter = 'pending'
                        };
                    };
                    w26.paramsGenerator_ = x26;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(u26, {
                        label: '订正问题', count: this.countOf('pending'),
                        active: this.filter === 'pending'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((q26, r26) => {
                if (r26) {
                    let s26 = new FilterTab(this, {
                        label: '成绩波动', count: this.countOf('fluctuate'),
                        active: this.filter === 'fluctuate', onTap: () => this.filter = 'fluctuate'
                    }, undefined, q26, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 105, col: 13 });
                    ViewPU.create(s26);
                    let t26 = () => {
                        return {
                            label: '成绩波动',
                            count: this.countOf('fluctuate'),
                            active: this.filter === 'fluctuate',
                            onTap: () => this.filter = 'fluctuate'
                        };
                    };
                    s26.paramsGenerator_ = t26;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(q26, {
                        label: '成绩波动', count: this.countOf('fluctuate'),
                        active: this.filter === 'fluctuate'
                    });
                }
            }, { name: "FilterTab" });
        }
        Row.pop();
        this.observeComponentCreation2((o26, p26) => {
            Column.create({ space: Space.S3 });
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((e26, f26) => {
            ForEach.create();
            const g26 = i26 => {
                const j26 = i26;
                {
                    this.observeComponentCreation2((k26, l26) => {
                        if (l26) {
                            let m26 = new AlertCard(this, { item: j26 }, undefined, k26, () => { }, { page: "entry/src/main/ets/pages/Alerts.ets", line: 115, col: 15 });
                            ViewPU.create(m26);
                            let n26 = () => {
                                return {
                                    item: j26
                                };
                            };
                            m26.paramsGenerator_ = n26;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(k26, {
                                item: j26
                            });
                        }
                    }, { name: "AlertCard" });
                }
            };
            this.forEachUpdateFunction(e26, this.view(), g26, (h26: AlertItem) => h26.warningId, false, false);
        }, ForEach);
        ForEach.pop();
        Column.pop();
        Column.pop();
        Scroll.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(d26: Object): void {
    }
}
