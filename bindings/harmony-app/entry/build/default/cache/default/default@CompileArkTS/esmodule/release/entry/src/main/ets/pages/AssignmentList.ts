if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface AssignmentListPage_Params {
    all?: AssignmentSummary[];
    filter?: AssignmentFilter;
}
import { Skeleton, Space } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { AssignmentSummary, AssignmentFilter } from '../common/Models';
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { repo, filterAssignments, ratio } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { TopBar } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { FilterTab } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { AssignmentCard } from "@bundle:com.drafftink.homework/entry/ets/components/Cards";
import { SummaryCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
export class AssignmentListPage extends ViewPU {
    constructor(b35, c35, d35, e35 = -1, f35 = undefined, g35) {
        super(b35, d35, e35, g35);
        if (typeof f35 === "function") {
            this.paramsGenerator_ = f35;
        }
        this.__all = new ObservedPropertyObjectPU([], this, "all");
        this.__filter = new ObservedPropertySimplePU('all', this, "filter");
        this.setInitiallyProvidedValue(c35);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(a35: AssignmentListPage_Params) {
        if (a35.all !== undefined) {
            this.all = a35.all;
        }
        if (a35.filter !== undefined) {
            this.filter = a35.filter;
        }
    }
    updateStateVars(z34: AssignmentListPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(y34) {
        this.__all.purgeDependencyOnElmtId(y34);
        this.__filter.purgeDependencyOnElmtId(y34);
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
    set all(x34: AssignmentSummary[]) {
        this.__all.set(x34);
    }
    private __filter: ObservedPropertySimplePU<AssignmentFilter>;
    get filter() {
        return this.__filter.get();
    }
    set filter(w34: AssignmentFilter) {
        this.__filter.set(w34);
    }
    aboutToAppear() {
        this.all = repo().getAssignments(classId());
    }
    private view(): AssignmentSummary[] {
        return filterAssignments(this.all, this.filter);
    }
    private submitRate(): number {
        let t34 = 0;
        let u34 = 0;
        this.all.forEach((v34: AssignmentSummary) => {
            t34 += v34.submitted;
            u34 += v34.totalStudents;
        });
        return Math.round(ratio(t34, u34) * 100);
    }
    private correctionRate(): number {
        let q34 = 0;
        let r34 = 0;
        this.all.forEach((s34: AssignmentSummary) => {
            q34 += s34.correctionDone;
            r34 += s34.submitted;
        });
        return Math.round(ratio(q34, r34) * 100);
    }
    private missingTotal(): number {
        let o34 = 0;
        this.all.forEach((p34: AssignmentSummary) => { o34 += p34.missing; });
        return o34;
    }
    private countOf(n34: AssignmentFilter): number {
        return filterAssignments(this.all, n34).length;
    }
    initialRender() {
        this.observeComponentCreation2((l34, m34) => {
            Column.create();
            Column.width('100%');
            Column.height('100%');
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        {
            this.observeComponentCreation2((h34, i34) => {
                if (i34) {
                    let j34 = new TopBar(this, {
                        title: '作业列表',
                        subtitle: `共 ${this.all.length} 次作业`,
                        showBack: true
                    }, undefined, h34, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 66, col: 7 });
                    ViewPU.create(j34);
                    let k34 = () => {
                        return {
                            title: '作业列表',
                            subtitle: `共 ${this.all.length} 次作业`,
                            showBack: true
                        };
                    };
                    j34.paramsGenerator_ = k34;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(h34, {
                        title: '作业列表',
                        subtitle: `共 ${this.all.length} 次作业`,
                        showBack: true
                    });
                }
            }, { name: "TopBar" });
        }
        this.observeComponentCreation2((f34, g34) => {
            Scroll.create();
            Scroll.layoutWeight(1);
            Scroll.scrollBar(BarState.Off);
            Scroll.backgroundColor(Skeleton.BG);
        }, Scroll);
        this.observeComponentCreation2((d34, e34) => {
            Column.create({ space: Space.S4 });
            Column.width('100%');
            Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
        }, Column);
        this.observeComponentCreation2((b34, c34) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((x33, y33) => {
                if (y33) {
                    let z33 = new SummaryCard(this, {
                        label: '提交率', value: `${this.submitRate()}%`,
                        subtext: '近两周', accent: 'ok'
                    }, undefined, x33, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 76, col: 13 });
                    ViewPU.create(z33);
                    let a34 = () => {
                        return {
                            label: '提交率',
                            value: `${this.submitRate()}%`,
                            subtext: '近两周',
                            accent: 'ok'
                        };
                    };
                    z33.paramsGenerator_ = a34;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(x33, {
                        label: '提交率', value: `${this.submitRate()}%`,
                        subtext: '近两周', accent: 'ok'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((t33, u33) => {
                if (u33) {
                    let v33 = new SummaryCard(this, {
                        label: '订正率', value: `${this.correctionRate()}%`,
                        subtext: '已订正/已交', accent: 'warn'
                    }, undefined, t33, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 80, col: 13 });
                    ViewPU.create(v33);
                    let w33 = () => {
                        return {
                            label: '订正率',
                            value: `${this.correctionRate()}%`,
                            subtext: '已订正/已交',
                            accent: 'warn'
                        };
                    };
                    v33.paramsGenerator_ = w33;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(t33, {
                        label: '订正率', value: `${this.correctionRate()}%`,
                        subtext: '已订正/已交', accent: 'warn'
                    });
                }
            }, { name: "SummaryCard" });
        }
        {
            this.observeComponentCreation2((p33, q33) => {
                if (q33) {
                    let r33 = new SummaryCard(this, {
                        label: '未交', value: `${this.missingTotal()}`,
                        subtext: '人次', accent: 'urgent'
                    }, undefined, p33, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 84, col: 13 });
                    ViewPU.create(r33);
                    let s33 = () => {
                        return {
                            label: '未交',
                            value: `${this.missingTotal()}`,
                            subtext: '人次',
                            accent: 'urgent'
                        };
                    };
                    r33.paramsGenerator_ = s33;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(p33, {
                        label: '未交', value: `${this.missingTotal()}`,
                        subtext: '人次', accent: 'urgent'
                    });
                }
            }, { name: "SummaryCard" });
        }
        Row.pop();
        this.observeComponentCreation2((n33, o33) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((j33, k33) => {
                if (k33) {
                    let l33 = new FilterTab(this, {
                        label: '全部', count: this.countOf('all'),
                        active: this.filter === 'all',
                        onTap: () => this.filter = 'all'
                    }, undefined, j33, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 93, col: 13 });
                    ViewPU.create(l33);
                    let m33 = () => {
                        return {
                            label: '全部',
                            count: this.countOf('all'),
                            active: this.filter === 'all',
                            onTap: () => this.filter = 'all'
                        };
                    };
                    l33.paramsGenerator_ = m33;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(j33, {
                        label: '全部', count: this.countOf('all'),
                        active: this.filter === 'all'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((f33, g33) => {
                if (g33) {
                    let h33 = new FilterTab(this, {
                        label: '有未交', count: this.countOf('missing'),
                        active: this.filter === 'missing',
                        onTap: () => this.filter = 'missing'
                    }, undefined, f33, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 98, col: 13 });
                    ViewPU.create(h33);
                    let i33 = () => {
                        return {
                            label: '有未交',
                            count: this.countOf('missing'),
                            active: this.filter === 'missing',
                            onTap: () => this.filter = 'missing'
                        };
                    };
                    h33.paramsGenerator_ = i33;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(f33, {
                        label: '有未交', count: this.countOf('missing'),
                        active: this.filter === 'missing'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((b33, c33) => {
                if (c33) {
                    let d33 = new FilterTab(this, {
                        label: '待订正', count: this.countOf('pending'),
                        active: this.filter === 'pending',
                        onTap: () => this.filter = 'pending'
                    }, undefined, b33, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 103, col: 13 });
                    ViewPU.create(d33);
                    let e33 = () => {
                        return {
                            label: '待订正',
                            count: this.countOf('pending'),
                            active: this.filter === 'pending',
                            onTap: () => this.filter = 'pending'
                        };
                    };
                    d33.paramsGenerator_ = e33;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(b33, {
                        label: '待订正', count: this.countOf('pending'),
                        active: this.filter === 'pending'
                    });
                }
            }, { name: "FilterTab" });
        }
        {
            this.observeComponentCreation2((x32, y32) => {
                if (y32) {
                    let z32 = new FilterTab(this, {
                        label: '二次订正', count: this.countOf('re'),
                        active: this.filter === 're',
                        onTap: () => this.filter = 're'
                    }, undefined, x32, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 108, col: 13 });
                    ViewPU.create(z32);
                    let a33 = () => {
                        return {
                            label: '二次订正',
                            count: this.countOf('re'),
                            active: this.filter === 're',
                            onTap: () => this.filter = 're'
                        };
                    };
                    z32.paramsGenerator_ = a33;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(x32, {
                        label: '二次订正', count: this.countOf('re'),
                        active: this.filter === 're'
                    });
                }
            }, { name: "FilterTab" });
        }
        Row.pop();
        this.observeComponentCreation2((v32, w32) => {
            Column.create({ space: Space.S3 });
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((l32, m32) => {
            ForEach.create();
            const n32 = p32 => {
                const q32 = p32;
                {
                    this.observeComponentCreation2((r32, s32) => {
                        if (s32) {
                            let t32 = new AssignmentCard(this, { data: q32 }, undefined, r32, () => { }, { page: "entry/src/main/ets/pages/AssignmentList.ets", line: 119, col: 15 });
                            ViewPU.create(t32);
                            let u32 = () => {
                                return {
                                    data: q32
                                };
                            };
                            t32.paramsGenerator_ = u32;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(r32, {
                                data: q32
                            });
                        }
                    }, { name: "AssignmentCard" });
                }
            };
            this.forEachUpdateFunction(l32, this.view(), n32, (o32: AssignmentSummary) => `${o32.id}`, false, false);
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
    public __resetStateVarsOnReuse__Internal(k32: Object): void {
    }
}
