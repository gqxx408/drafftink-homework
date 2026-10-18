if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface DashboardPage_Params {
    onOpenAssignments?: () => void;
    overview?: ClassOverview;
    attention?: AlertItem[];
}
import { Skeleton, Space } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { emptyClassOverview } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import type { ClassOverview, AlertItem } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { repo, openAlertCount } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { TopBar } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { SectionHeader, StatCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
import { BarChart, CorrectionBars } from "@bundle:com.drafftink.homework/entry/ets/components/Charts";
import { StudentCard } from "@bundle:com.drafftink.homework/entry/ets/components/Cards";
export class DashboardPage extends ViewPU {
    constructor(u38, v38, w38, x38 = -1, y38 = undefined, z38) {
        super(u38, w38, x38, z38);
        if (typeof y38 === "function") {
            this.paramsGenerator_ = y38;
        }
        this.onOpenAssignments = undefined;
        this.__overview = new ObservedPropertyObjectPU(emptyClassOverview(), this, "overview");
        this.__attention = new ObservedPropertyObjectPU([], this, "attention");
        this.setInitiallyProvidedValue(v38);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(t38: DashboardPage_Params) {
        if (t38.onOpenAssignments !== undefined) {
            this.onOpenAssignments = t38.onOpenAssignments;
        }
        if (t38.overview !== undefined) {
            this.overview = t38.overview;
        }
        if (t38.attention !== undefined) {
            this.attention = t38.attention;
        }
    }
    updateStateVars(s38: DashboardPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(r38) {
        this.__overview.purgeDependencyOnElmtId(r38);
        this.__attention.purgeDependencyOnElmtId(r38);
    }
    aboutToBeDeleted() {
        this.__overview.aboutToBeDeleted();
        this.__attention.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private onOpenAssignments?: () => void;
    private __overview: ObservedPropertyObjectPU<ClassOverview>;
    get overview() {
        return this.__overview.get();
    }
    set overview(q38: ClassOverview) {
        this.__overview.set(q38);
    }
    private __attention: ObservedPropertyObjectPU<AlertItem[]>;
    get attention() {
        return this.__attention.get();
    }
    set attention(p38: AlertItem[]) {
        this.__attention.set(p38);
    }
    aboutToAppear() {
        const l38 = repo();
        this.overview = l38.getOverview(classId());
        this.attention = l38.getAlerts(classId())
            .filter((o38: AlertItem) => o38.status === 'Open')
            .sort((m38: AlertItem, n38: AlertItem) => this.rank(m38.severity) - this.rank(n38.severity));
    }
    private rank(k38: string): number {
        return k38 === 'High' ? 0 : (k38 === 'Medium' ? 1 : 2);
    }
    initialRender() {
        this.observeComponentCreation2((i38, j38) => {
            Column.create();
            Column.width('100%');
            Column.height('100%');
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        {
            this.observeComponentCreation2((e38, f38) => {
                if (f38) {
                    let g38 = new TopBar(this, {
                        title: this.overview.className,
                        subtitle: `共${this.overview.studentCount}名学生 · 今日概览`,
                        badge: openAlertCount(repo().getAlerts(classId()))
                    }, undefined, e38, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 43, col: 7 });
                    ViewPU.create(g38);
                    let h38 = () => {
                        return {
                            title: this.overview.className,
                            subtitle: `共${this.overview.studentCount}名学生 · 今日概览`,
                            badge: openAlertCount(repo().getAlerts(classId()))
                        };
                    };
                    g38.paramsGenerator_ = h38;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(e38, {
                        title: this.overview.className,
                        subtitle: `共${this.overview.studentCount}名学生 · 今日概览`,
                        badge: openAlertCount(repo().getAlerts(classId()))
                    });
                }
            }, { name: "TopBar" });
        }
        this.observeComponentCreation2((c38, d38) => {
            Scroll.create();
            Scroll.layoutWeight(1);
            Scroll.scrollBar(BarState.Off);
            Scroll.backgroundColor(Skeleton.BG);
        }, Scroll);
        this.observeComponentCreation2((a38, b38) => {
            Column.create({ space: Space.S6 });
            Column.width('100%');
            Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
        }, Column);
        this.observeComponentCreation2((y37, z37) => {
            Column.create();
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((u37, v37) => {
                if (v37) {
                    let w37 = new SectionHeader(this, {
                        title: '今日作业',
                        linkText: '查看全部',
                        onLink: () => {
                            if (this.onOpenAssignments) {
                                this.onOpenAssignments();
                            }
                        }
                    }, undefined, u37, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 53, col: 13 });
                    ViewPU.create(w37);
                    let x37 = () => {
                        return {
                            title: '今日作业',
                            linkText: '查看全部',
                            onLink: () => {
                                if (this.onOpenAssignments) {
                                    this.onOpenAssignments();
                                }
                            }
                        };
                    };
                    w37.paramsGenerator_ = x37;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(u37, {
                        title: '今日作业',
                        linkText: '查看全部'
                    });
                }
            }, { name: "SectionHeader" });
        }
        this.observeComponentCreation2((s37, t37) => {
            Row.create({ space: Space.S3 });
        }, Row);
        {
            this.observeComponentCreation2((o37, p37) => {
                if (p37) {
                    let q37 = new StatCard(this, {
                        label: '作业次数',
                        value: `${this.overview.todayAssignmentCount}`,
                        subtext: `${this.overview.todayAssignmentCount}门学科`,
                        accent: 'muted'
                    }, undefined, o37, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 63, col: 15 });
                    ViewPU.create(q37);
                    let r37 = () => {
                        return {
                            label: '作业次数',
                            value: `${this.overview.todayAssignmentCount}`,
                            subtext: `${this.overview.todayAssignmentCount}门学科`,
                            accent: 'muted'
                        };
                    };
                    q37.paramsGenerator_ = r37;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(o37, {
                        label: '作业次数',
                        value: `${this.overview.todayAssignmentCount}`,
                        subtext: `${this.overview.todayAssignmentCount}门学科`,
                        accent: 'muted'
                    });
                }
            }, { name: "StatCard" });
        }
        {
            this.observeComponentCreation2((k37, l37) => {
                if (l37) {
                    let m37 = new StatCard(this, {
                        label: '已交',
                        value: `${this.overview.todaySubmitted}`,
                        subtext: `未交 ${this.overview.todayMissing} 人`,
                        accent: 'ok',
                        highlight: `${this.overview.todayMissing}`
                    }, undefined, k37, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 69, col: 15 });
                    ViewPU.create(m37);
                    let n37 = () => {
                        return {
                            label: '已交',
                            value: `${this.overview.todaySubmitted}`,
                            subtext: `未交 ${this.overview.todayMissing} 人`,
                            accent: 'ok',
                            highlight: `${this.overview.todayMissing}`
                        };
                    };
                    m37.paramsGenerator_ = n37;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(k37, {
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
        Column.pop();
        this.observeComponentCreation2((i37, j37) => {
            Column.create();
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((e37, f37) => {
                if (f37) {
                    let g37 = new SectionHeader(this, { title: '订正追踪' }, undefined, e37, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 82, col: 13 });
                    ViewPU.create(g37);
                    let h37 = () => {
                        return {
                            title: '订正追踪'
                        };
                    };
                    g37.paramsGenerator_ = h37;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(e37, {
                        title: '订正追踪'
                    });
                }
            }, { name: "SectionHeader" });
        }
        this.observeComponentCreation2((c37, d37) => {
            Row.create({ space: Space.S3 });
        }, Row);
        {
            this.observeComponentCreation2((y36, z36) => {
                if (z36) {
                    let a37 = new StatCard(this, {
                        label: '待订正',
                        value: `${this.overview.pendingCorrection}`,
                        subtext: '',
                        accent: 'warn'
                    }, undefined, y36, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 84, col: 15 });
                    ViewPU.create(a37);
                    let b37 = () => {
                        return {
                            label: '待订正',
                            value: `${this.overview.pendingCorrection}`,
                            subtext: '',
                            accent: 'warn'
                        };
                    };
                    a37.paramsGenerator_ = b37;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(y36, {
                        label: '待订正',
                        value: `${this.overview.pendingCorrection}`,
                        subtext: '',
                        accent: 'warn'
                    });
                }
            }, { name: "StatCard" });
        }
        {
            this.observeComponentCreation2((u36, v36) => {
                if (v36) {
                    let w36 = new StatCard(this, {
                        label: '二次订正',
                        value: `${this.overview.reCorrection}`,
                        subtext: '需重点关注',
                        accent: 'urgent'
                    }, undefined, u36, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 90, col: 15 });
                    ViewPU.create(w36);
                    let x36 = () => {
                        return {
                            label: '二次订正',
                            value: `${this.overview.reCorrection}`,
                            subtext: '需重点关注',
                            accent: 'urgent'
                        };
                    };
                    w36.paramsGenerator_ = x36;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(u36, {
                        label: '二次订正',
                        value: `${this.overview.reCorrection}`,
                        subtext: '需重点关注',
                        accent: 'urgent'
                    });
                }
            }, { name: "StatCard" });
        }
        Row.pop();
        Column.pop();
        this.observeComponentCreation2((s36, t36) => {
            Column.create();
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((o36, p36) => {
                if (p36) {
                    let q36 = new SectionHeader(this, { title: '本周提交率' }, undefined, o36, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 102, col: 13 });
                    ViewPU.create(q36);
                    let r36 = () => {
                        return {
                            title: '本周提交率'
                        };
                    };
                    q36.paramsGenerator_ = r36;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(o36, {
                        title: '本周提交率'
                    });
                }
            }, { name: "SectionHeader" });
        }
        {
            this.observeComponentCreation2((k36, l36) => {
                if (l36) {
                    let m36 = new BarChart(this, { data: repo().getWeekRates(classId()) }, undefined, k36, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 103, col: 13 });
                    ViewPU.create(m36);
                    let n36 = () => {
                        return {
                            data: repo().getWeekRates(classId())
                        };
                    };
                    m36.paramsGenerator_ = n36;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(k36, {
                        data: repo().getWeekRates(classId())
                    });
                }
            }, { name: "BarChart" });
        }
        Column.pop();
        this.observeComponentCreation2((i36, j36) => {
            Column.create();
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((e36, f36) => {
                if (f36) {
                    let g36 = new SectionHeader(this, { title: '订正概览' }, undefined, e36, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 109, col: 13 });
                    ViewPU.create(g36);
                    let h36 = () => {
                        return {
                            title: '订正概览'
                        };
                    };
                    g36.paramsGenerator_ = h36;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(e36, {
                        title: '订正概览'
                    });
                }
            }, { name: "SectionHeader" });
        }
        {
            this.observeComponentCreation2((a36, b36) => {
                if (b36) {
                    let c36 = new CorrectionBars(this, { slices: repo().getCorrectionSlices(classId()) }, undefined, a36, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 110, col: 13 });
                    ViewPU.create(c36);
                    let d36 = () => {
                        return {
                            slices: repo().getCorrectionSlices(classId())
                        };
                    };
                    c36.paramsGenerator_ = d36;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(a36, {
                        slices: repo().getCorrectionSlices(classId())
                    });
                }
            }, { name: "CorrectionBars" });
        }
        Column.pop();
        this.observeComponentCreation2((y35, z35) => {
            Column.create();
            Column.width('100%');
        }, Column);
        {
            this.observeComponentCreation2((u35, v35) => {
                if (v35) {
                    let w35 = new SectionHeader(this, { title: '需要关注' }, undefined, u35, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 116, col: 13 });
                    ViewPU.create(w35);
                    let x35 = () => {
                        return {
                            title: '需要关注'
                        };
                    };
                    w35.paramsGenerator_ = x35;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(u35, {
                        title: '需要关注'
                    });
                }
            }, { name: "SectionHeader" });
        }
        this.observeComponentCreation2((s35, t35) => {
            Column.create({ space: Space.S3 });
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((i35, j35) => {
            ForEach.create();
            const k35 = m35 => {
                const n35 = m35;
                {
                    this.observeComponentCreation2((o35, p35) => {
                        if (p35) {
                            let q35 = new StudentCard(this, {
                                studentId: n35.studentId,
                                name: n35.studentName,
                                studentNumber: n35.studentNumber,
                                reason: n35.reason,
                                severity: n35.severity
                            }, undefined, o35, () => { }, { page: "entry/src/main/ets/pages/Dashboard.ets", line: 119, col: 17 });
                            ViewPU.create(q35);
                            let r35 = () => {
                                return {
                                    studentId: n35.studentId,
                                    name: n35.studentName,
                                    studentNumber: n35.studentNumber,
                                    reason: n35.reason,
                                    severity: n35.severity
                                };
                            };
                            q35.paramsGenerator_ = r35;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(o35, {
                                studentId: n35.studentId,
                                name: n35.studentName,
                                studentNumber: n35.studentNumber,
                                reason: n35.reason,
                                severity: n35.severity
                            });
                        }
                    }, { name: "StudentCard" });
                }
            };
            this.forEachUpdateFunction(i35, this.attention, k35, (l35: AlertItem) => l35.warningId, false, false);
        }, ForEach);
        ForEach.pop();
        Column.pop();
        Column.pop();
        Column.pop();
        Scroll.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(h35: Object): void {
    }
}
