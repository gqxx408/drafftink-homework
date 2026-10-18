if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface AssignmentDetailPage_Params {
    pathStack?: NavPathStack;
    assignmentId?: number;
    classId?: number;
    data?: AssignmentSummary;
    subs?: SubmissionDetail[];
    tab?: string;
}
import { Skeleton, Space } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { takeAssignmentId, popPage } from "@bundle:com.drafftink.homework/entry/ets/common/Nav";
import { emptyAssignmentSummary } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import type { AssignmentSummary, SubmissionDetail } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import { repo, ratio } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { TopBar } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { FilterTab, Tag } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { SummaryCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
import { StudentRow } from "@bundle:com.drafftink.homework/entry/ets/components/Rows";
export class AssignmentDetailPage extends ViewPU {
    constructor(e32, f32, g32, h32 = -1, i32 = undefined, j32) {
        super(e32, g32, h32, j32);
        if (typeof i32 === "function") {
            this.paramsGenerator_ = i32;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__assignmentId = new ObservedPropertySimplePU(1, this, "assignmentId");
        this.__classId = new ObservedPropertySimplePU(1, this, "classId");
        this.__data = new ObservedPropertyObjectPU(emptyAssignmentSummary(), this, "data");
        this.__subs = new ObservedPropertyObjectPU([], this, "subs");
        this.__tab = new ObservedPropertySimplePU('submit', this, "tab");
        this.setInitiallyProvidedValue(f32);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(d32: AssignmentDetailPage_Params) {
        if (d32.assignmentId !== undefined) {
            this.assignmentId = d32.assignmentId;
        }
        if (d32.classId !== undefined) {
            this.classId = d32.classId;
        }
        if (d32.data !== undefined) {
            this.data = d32.data;
        }
        if (d32.subs !== undefined) {
            this.subs = d32.subs;
        }
        if (d32.tab !== undefined) {
            this.tab = d32.tab;
        }
    }
    updateStateVars(c32: AssignmentDetailPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(b32) {
        this.__pathStack.purgeDependencyOnElmtId(b32);
        this.__assignmentId.purgeDependencyOnElmtId(b32);
        this.__classId.purgeDependencyOnElmtId(b32);
        this.__data.purgeDependencyOnElmtId(b32);
        this.__subs.purgeDependencyOnElmtId(b32);
        this.__tab.purgeDependencyOnElmtId(b32);
    }
    aboutToBeDeleted() {
        this.__pathStack.aboutToBeDeleted();
        this.__assignmentId.aboutToBeDeleted();
        this.__classId.aboutToBeDeleted();
        this.__data.aboutToBeDeleted();
        this.__subs.aboutToBeDeleted();
        this.__tab.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __pathStack: ObservedPropertyAbstractPU<NavPathStack>;
    get pathStack() {
        return this.__pathStack.get();
    }
    set pathStack(a32: NavPathStack) {
        this.__pathStack.set(a32);
    }
    private __assignmentId: ObservedPropertySimplePU<number>;
    get assignmentId() {
        return this.__assignmentId.get();
    }
    set assignmentId(z31: number) {
        this.__assignmentId.set(z31);
    }
    private __classId: ObservedPropertySimplePU<number>;
    get classId() {
        return this.__classId.get();
    }
    set classId(y31: number) {
        this.__classId.set(y31);
    }
    private __data: ObservedPropertyObjectPU<AssignmentSummary>;
    get data() {
        return this.__data.get();
    }
    set data(x31: AssignmentSummary) {
        this.__data.set(x31);
    }
    private __subs: ObservedPropertyObjectPU<SubmissionDetail[]>;
    get subs() {
        return this.__subs.get();
    }
    set subs(w31: SubmissionDetail[]) {
        this.__subs.set(w31);
    }
    private __tab: ObservedPropertySimplePU<string>;
    get tab() {
        return this.__tab.get();
    }
    set tab(v31: string) {
        this.__tab.set(v31);
    }
    aboutToAppear() {
        this.classId = classId();
        this.assignmentId = takeAssignmentId(this.assignmentId);
        const t31 = repo();
        this.data = t31.getAssignments(this.classId)
            .filter((u31: AssignmentSummary) => u31.id === this.assignmentId)[0];
        this.subs = t31.getSubmissions(this.classId, this.assignmentId);
    }
    private view(): SubmissionDetail[] {
        if (this.tab === 'submit') {
            return this.subs;
        }
        return this.subs.filter((s31: SubmissionDetail) => s31.correctionStatus !== '已订正');
    }
    private submitRate(): number {
        return Math.round(ratio(this.data.submitted, this.data.totalStudents) * 100);
    }
    private correctionRate(): number {
        return Math.round(ratio(this.data.correctionDone, this.data.submitted) * 100);
    }
    private correctionPendingCount(): number {
        let q31 = 0;
        this.subs.forEach((r31: SubmissionDetail) => {
            if (r31.correctionStatus !== '已订正' && r31.correctionStatus !== '无需订正') {
                q31++;
            }
        });
        return q31;
    }
    initialRender() {
        this.observeComponentCreation2((k29, l29) => {
            NavDestination.create(() => {
                this.observeComponentCreation2((o31, p31) => {
                    Column.create();
                }, Column);
                {
                    this.observeComponentCreation2((k31, l31) => {
                        if (l31) {
                            let m31 = new TopBar(this, {
                                title: '作业详情',
                                showBack: true,
                                onBack: () => popPage(this.pathStack)
                            }, undefined, k31, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 74, col: 9 });
                            ViewPU.create(m31);
                            let n31 = () => {
                                return {
                                    title: '作业详情',
                                    showBack: true,
                                    onBack: () => popPage(this.pathStack)
                                };
                            };
                            m31.paramsGenerator_ = n31;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(k31, {
                                title: '作业详情',
                                showBack: true
                            });
                        }
                    }, { name: "TopBar" });
                }
                this.observeComponentCreation2((i31, j31) => {
                    Scroll.create();
                    Scroll.layoutWeight(1);
                    Scroll.scrollBar(BarState.Off);
                    Scroll.backgroundColor(Skeleton.BG);
                }, Scroll);
                this.observeComponentCreation2((g31, h31) => {
                    Column.create({ space: Space.S4 });
                    Column.width('100%');
                    Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
                }, Column);
                this.observeComponentCreation2((e31, f31) => {
                    Column.create({ space: Space.S2 });
                    Column.alignItems(HorizontalAlign.Start);
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((c31, d31) => {
                    Row.create({ space: Space.S2 });
                }, Row);
                this.observeComponentCreation2((a31, b31) => {
                    Text.create(this.data.title);
                    Text.fontSize(20);
                    Text.fontWeight(600);
                    Text.fontColor(Skeleton.TEXT_PRIMARY);
                    Text.maxLines(2);
                }, Text);
                Text.pop();
                {
                    this.observeComponentCreation2((w30, x30) => {
                        if (x30) {
                            let y30 = new Tag(this, { text: this.data.subject, color: Skeleton.ACCENT }, undefined, w30, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 90, col: 15 });
                            ViewPU.create(y30);
                            let z30 = () => {
                                return {
                                    text: this.data.subject,
                                    color: Skeleton.ACCENT
                                };
                            };
                            y30.paramsGenerator_ = z30;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(w30, {
                                text: this.data.subject, color: Skeleton.ACCENT
                            });
                        }
                    }, { name: "Tag" });
                }
                Row.pop();
                this.observeComponentCreation2((u30, v30) => {
                    Text.create(`${this.data.date} · ${this.data.examType}`);
                    Text.fontSize(14);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                Column.pop();
                this.observeComponentCreation2((s30, t30) => {
                    Row.create({ space: Space.S3 });
                    Row.width('100%');
                }, Row);
                {
                    this.observeComponentCreation2((o30, p30) => {
                        if (p30) {
                            let q30 = new SummaryCard(this, {
                                label: '提交率', value: `${this.submitRate()}%`,
                                subtext: `${this.data.submitted}/${this.data.totalStudents}`
                            }, undefined, o30, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 101, col: 13 });
                            ViewPU.create(q30);
                            let r30 = () => {
                                return {
                                    label: '提交率',
                                    value: `${this.submitRate()}%`,
                                    subtext: `${this.data.submitted}/${this.data.totalStudents}`
                                };
                            };
                            q30.paramsGenerator_ = r30;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(o30, {
                                label: '提交率', value: `${this.submitRate()}%`,
                                subtext: `${this.data.submitted}/${this.data.totalStudents}`
                            });
                        }
                    }, { name: "SummaryCard" });
                }
                {
                    this.observeComponentCreation2((k30, l30) => {
                        if (l30) {
                            let m30 = new SummaryCard(this, {
                                label: '订正率', value: `${this.correctionRate()}%`,
                                subtext: `${this.data.correctionDone}/${this.data.submitted}`
                            }, undefined, k30, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 105, col: 13 });
                            ViewPU.create(m30);
                            let n30 = () => {
                                return {
                                    label: '订正率',
                                    value: `${this.correctionRate()}%`,
                                    subtext: `${this.data.correctionDone}/${this.data.submitted}`
                                };
                            };
                            m30.paramsGenerator_ = n30;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(k30, {
                                label: '订正率', value: `${this.correctionRate()}%`,
                                subtext: `${this.data.correctionDone}/${this.data.submitted}`
                            });
                        }
                    }, { name: "SummaryCard" });
                }
                Row.pop();
                this.observeComponentCreation2((i30, j30) => {
                    Row.create({ space: Space.S2 });
                    Row.width('100%');
                }, Row);
                {
                    this.observeComponentCreation2((e30, f30) => {
                        if (f30) {
                            let g30 = new FilterTab(this, {
                                label: '提交情况', count: this.data.submitted,
                                active: this.tab === 'submit',
                                onTap: () => this.tab = 'submit'
                            }, undefined, e30, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 114, col: 13 });
                            ViewPU.create(g30);
                            let h30 = () => {
                                return {
                                    label: '提交情况',
                                    count: this.data.submitted,
                                    active: this.tab === 'submit',
                                    onTap: () => this.tab = 'submit'
                                };
                            };
                            g30.paramsGenerator_ = h30;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(e30, {
                                label: '提交情况', count: this.data.submitted,
                                active: this.tab === 'submit'
                            });
                        }
                    }, { name: "FilterTab" });
                }
                {
                    this.observeComponentCreation2((a30, b30) => {
                        if (b30) {
                            let c30 = new FilterTab(this, {
                                label: '订正情况', count: this.correctionPendingCount(),
                                active: this.tab === 'correction',
                                onTap: () => this.tab = 'correction'
                            }, undefined, a30, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 119, col: 13 });
                            ViewPU.create(c30);
                            let d30 = () => {
                                return {
                                    label: '订正情况',
                                    count: this.correctionPendingCount(),
                                    active: this.tab === 'correction',
                                    onTap: () => this.tab = 'correction'
                                };
                            };
                            c30.paramsGenerator_ = d30;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(a30, {
                                label: '订正情况', count: this.correctionPendingCount(),
                                active: this.tab === 'correction'
                            });
                        }
                    }, { name: "FilterTab" });
                }
                this.observeComponentCreation2((y29, z29) => {
                    Blank.create();
                    Blank.layoutWeight(1);
                }, Blank);
                Blank.pop();
                Row.pop();
                this.observeComponentCreation2((w29, x29) => {
                    Column.create();
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((m29, n29) => {
                    ForEach.create();
                    const o29 = q29 => {
                        const r29 = q29;
                        {
                            this.observeComponentCreation2((s29, t29) => {
                                if (t29) {
                                    let u29 = new StudentRow(this, { data: r29 }, undefined, s29, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 131, col: 15 });
                                    ViewPU.create(u29);
                                    let v29 = () => {
                                        return {
                                            data: r29
                                        };
                                    };
                                    u29.paramsGenerator_ = v29;
                                }
                                else {
                                    this.updateStateVarsOfChildByElmtId(s29, {
                                        data: r29
                                    });
                                }
                            }, { name: "StudentRow" });
                        }
                    };
                    this.forEachUpdateFunction(m29, this.view(), o29, (p29: SubmissionDetail) => `${p29.studentId}`, false, false);
                }, ForEach);
                ForEach.pop();
                Column.pop();
                Column.pop();
                Scroll.pop();
                Column.pop();
            }, { moduleName: "entry", pagePath: "entry/src/main/ets/pages/AssignmentDetail" });
            NavDestination.title('作业详情');
        }, NavDestination);
        NavDestination.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(j29: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
