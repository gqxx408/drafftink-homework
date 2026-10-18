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
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__assignmentId = new ObservedPropertySimplePU(1, this, "assignmentId");
        this.__classId = new ObservedPropertySimplePU(1, this, "classId");
        this.__data = new ObservedPropertyObjectPU(emptyAssignmentSummary(), this, "data");
        this.__subs = new ObservedPropertyObjectPU([], this, "subs");
        this.__tab = new ObservedPropertySimplePU('submit', this, "tab");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: AssignmentDetailPage_Params) {
        if (params.assignmentId !== undefined) {
            this.assignmentId = params.assignmentId;
        }
        if (params.classId !== undefined) {
            this.classId = params.classId;
        }
        if (params.data !== undefined) {
            this.data = params.data;
        }
        if (params.subs !== undefined) {
            this.subs = params.subs;
        }
        if (params.tab !== undefined) {
            this.tab = params.tab;
        }
    }
    updateStateVars(params: AssignmentDetailPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__pathStack.purgeDependencyOnElmtId(rmElmtId);
        this.__assignmentId.purgeDependencyOnElmtId(rmElmtId);
        this.__classId.purgeDependencyOnElmtId(rmElmtId);
        this.__data.purgeDependencyOnElmtId(rmElmtId);
        this.__subs.purgeDependencyOnElmtId(rmElmtId);
        this.__tab.purgeDependencyOnElmtId(rmElmtId);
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
    set pathStack(newValue: NavPathStack) {
        this.__pathStack.set(newValue);
    }
    private __assignmentId: ObservedPropertySimplePU<number>;
    get assignmentId() {
        return this.__assignmentId.get();
    }
    set assignmentId(newValue: number) {
        this.__assignmentId.set(newValue);
    }
    private __classId: ObservedPropertySimplePU<number>;
    get classId() {
        return this.__classId.get();
    }
    set classId(newValue: number) {
        this.__classId.set(newValue);
    }
    private __data: ObservedPropertyObjectPU<AssignmentSummary>;
    get data() {
        return this.__data.get();
    }
    set data(newValue: AssignmentSummary) {
        this.__data.set(newValue);
    }
    private __subs: ObservedPropertyObjectPU<SubmissionDetail[]>;
    get subs() {
        return this.__subs.get();
    }
    set subs(newValue: SubmissionDetail[]) {
        this.__subs.set(newValue);
    }
    private __tab: ObservedPropertySimplePU<string>; // submit | correction
    get tab() {
        return this.__tab.get();
    }
    set tab(newValue: string) {
        this.__tab.set(newValue);
    }
    aboutToAppear() {
        // classId 取会话态（首启建班时已写入），不再从路由参数猜
        this.classId = classId();
        // 入参由 pushAssignmentDetail 存到模块级，这里取走即清空
        this.assignmentId = takeAssignmentId(this.assignmentId);
        const r = repo();
        this.data = r.getAssignments(this.classId)
            .filter((a: AssignmentSummary) => a.id === this.assignmentId)[0];
        this.subs = r.getSubmissions(this.classId, this.assignmentId);
    }
    /** 当前页签下要显示的学生行（提交：全部；订正：未订正的） */
    private view(): SubmissionDetail[] {
        if (this.tab === 'submit') {
            return this.subs;
        }
        return this.subs.filter((s: SubmissionDetail) => s.correctionStatus !== '已订正');
    }
    private submitRate(): number {
        return Math.round(ratio(this.data.submitted, this.data.totalStudents) * 100);
    }
    private correctionRate(): number {
        return Math.round(ratio(this.data.correctionDone, this.data.submitted) * 100);
    }
    private correctionPendingCount(): number {
        let n = 0;
        this.subs.forEach((s: SubmissionDetail) => {
            if (s.correctionStatus !== '已订正' && s.correctionStatus !== '无需订正') {
                n++;
            }
        });
        return n;
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            NavDestination.create(() => {
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create();
                }, Column);
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new TopBar(this, {
                                title: '作业详情',
                                showBack: true,
                                onBack: () => popPage(this.pathStack)
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 74, col: 9 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    title: '作业详情',
                                    showBack: true,
                                    onBack: () => popPage(this.pathStack)
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                title: '作业详情',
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
                    /* ── 标题区 ── */
                    Column.create({ space: Space.S2 });
                    /* ── 标题区 ── */
                    Column.alignItems(HorizontalAlign.Start);
                    /* ── 标题区 ── */
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Row.create({ space: Space.S2 });
                }, Row);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(this.data.title);
                    Text.fontSize(20);
                    Text.fontWeight(600);
                    Text.fontColor(Skeleton.TEXT_PRIMARY);
                    Text.maxLines(2);
                }, Text);
                Text.pop();
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new Tag(this, { text: this.data.subject, color: Skeleton.ACCENT }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 90, col: 15 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    text: this.data.subject,
                                    color: Skeleton.ACCENT
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                text: this.data.subject, color: Skeleton.ACCENT
                            });
                        }
                    }, { name: "Tag" });
                }
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(`${this.data.date} · ${this.data.examType}`);
                    Text.fontSize(14);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                /* ── 标题区 ── */
                Column.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    /* ── 提交率 / 订正率 ── */
                    Row.create({ space: Space.S3 });
                    /* ── 提交率 / 订正率 ── */
                    Row.width('100%');
                }, Row);
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new SummaryCard(this, {
                                label: '提交率', value: `${this.submitRate()}%`,
                                subtext: `${this.data.submitted}/${this.data.totalStudents}`
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 101, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    label: '提交率',
                                    value: `${this.submitRate()}%`,
                                    subtext: `${this.data.submitted}/${this.data.totalStudents}`
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                label: '提交率', value: `${this.submitRate()}%`,
                                subtext: `${this.data.submitted}/${this.data.totalStudents}`
                            });
                        }
                    }, { name: "SummaryCard" });
                }
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new SummaryCard(this, {
                                label: '订正率', value: `${this.correctionRate()}%`,
                                subtext: `${this.data.correctionDone}/${this.data.submitted}`
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 105, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    label: '订正率',
                                    value: `${this.correctionRate()}%`,
                                    subtext: `${this.data.correctionDone}/${this.data.submitted}`
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                label: '订正率', value: `${this.correctionRate()}%`,
                                subtext: `${this.data.correctionDone}/${this.data.submitted}`
                            });
                        }
                    }, { name: "SummaryCard" });
                }
                /* ── 提交率 / 订正率 ── */
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    /* ── 页签 ── */
                    Row.create({ space: Space.S2 });
                    /* ── 页签 ── */
                    Row.width('100%');
                }, Row);
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new FilterTab(this, {
                                label: '提交情况', count: this.data.submitted,
                                active: this.tab === 'submit',
                                onTap: () => this.tab = 'submit'
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 114, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    label: '提交情况',
                                    count: this.data.submitted,
                                    active: this.tab === 'submit',
                                    onTap: () => this.tab = 'submit'
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                label: '提交情况', count: this.data.submitted,
                                active: this.tab === 'submit'
                            });
                        }
                    }, { name: "FilterTab" });
                }
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new FilterTab(this, {
                                label: '订正情况', count: this.correctionPendingCount(),
                                active: this.tab === 'correction',
                                onTap: () => this.tab = 'correction'
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 119, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    label: '订正情况',
                                    count: this.correctionPendingCount(),
                                    active: this.tab === 'correction',
                                    onTap: () => this.tab = 'correction'
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                label: '订正情况', count: this.correctionPendingCount(),
                                active: this.tab === 'correction'
                            });
                        }
                    }, { name: "FilterTab" });
                }
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Blank.create();
                    Blank.layoutWeight(1);
                }, Blank);
                Blank.pop();
                /* ── 页签 ── */
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    /* ── 学生行列表 ── */
                    Column.create();
                    /* ── 学生行列表 ── */
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    ForEach.create();
                    const forEachItemGenFunction = _item => {
                        const s = _item;
                        {
                            this.observeComponentCreation2((elmtId, isInitialRender) => {
                                if (isInitialRender) {
                                    let componentCall = new StudentRow(this, { data: s }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/AssignmentDetail.ets", line: 131, col: 15 });
                                    ViewPU.create(componentCall);
                                    let paramsLambda = () => {
                                        return {
                                            data: s
                                        };
                                    };
                                    componentCall.paramsGenerator_ = paramsLambda;
                                }
                                else {
                                    this.updateStateVarsOfChildByElmtId(elmtId, {
                                        data: s
                                    });
                                }
                            }, { name: "StudentRow" });
                        }
                    };
                    this.forEachUpdateFunction(elmtId, this.view(), forEachItemGenFunction, (s: SubmissionDetail) => `${s.studentId}`, false, false);
                }, ForEach);
                ForEach.pop();
                /* ── 学生行列表 ── */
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
