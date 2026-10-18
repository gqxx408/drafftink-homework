if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface TimelineItem_Params {
    data?: StudentRecord;
    isLast?: boolean;
}
interface StudentRow_Params {
    pathStack?: NavPathStack;
    data?: SubmissionDetail;
}
import { Skeleton, Space, Radius, TypeScale, Weight, levelColor, correctionColor } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { emptySubmissionDetail, emptyStudentRecord } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import type { SubmissionDetail, StudentRecord } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import { StatusBadge } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { pushStudentDetail } from "@bundle:com.drafftink.homework/entry/ets/common/Nav";
export class StudentRow extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__data = new SynchedPropertyObjectOneWayPU(params.data, this, "data");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: StudentRow_Params) {
        if (params.data === undefined) {
            this.__data.set(emptySubmissionDetail());
        }
    }
    updateStateVars(params: StudentRow_Params) {
        this.__data.reset(params.data);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__pathStack.purgeDependencyOnElmtId(rmElmtId);
        this.__data.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__pathStack.aboutToBeDeleted();
        this.__data.aboutToBeDeleted();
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
    private __data: SynchedPropertySimpleOneWayPU<SubmissionDetail>;
    get data() {
        return this.__data.get();
    }
    set data(newValue: SubmissionDetail) {
        this.__data.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
            Row.padding({ top: Space.S3, bottom: Space.S3 });
            Row.onClick(() => {
                pushStudentDetail(this.pathStack, this.data.studentId);
            });
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 左侧严重度色条：无预警时不渲染（宽度 0）
            Row.create();
            // 左侧严重度色条：无预警时不渲染（宽度 0）
            Row.width(this.data.topSeverity ? 3 : 0);
            // 左侧严重度色条：无预警时不渲染（宽度 0）
            Row.height(32);
            // 左侧严重度色条：无预警时不渲染（宽度 0）
            Row.backgroundColor(this.data.topSeverity ? levelColor(this.data.topSeverity) : 'transparent');
            // 左侧严重度色条：无预警时不渲染（宽度 0）
            Row.borderRadius(Radius.SM);
        }, Row);
        // 左侧严重度色条：无预警时不渲染（宽度 0）
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 姓名 + 学号
            Column.create({ space: 2 });
            // 姓名 + 学号
            Column.alignItems(HorizontalAlign.Start);
            // 姓名 + 学号
            Column.width(72);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.data.studentName);
            Text.fontSize(TypeScale.BODY_MD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.data.studentNumber);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        // 姓名 + 学号
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 分数（未录用 '—'）
            Text.create(this.data.score);
            // 分数（未录用 '—'）
            Text.fontSize(TypeScale.TITLE_SM);
            // 分数（未录用 '—'）
            Text.fontWeight(Weight.MEDIUM);
            // 分数（未录用 '—'）
            Text.fontColor(this.data.score === '—' ? Skeleton.TEXT_MUTED : Skeleton.TEXT_PRIMARY);
            // 分数（未录用 '—'）
            Text.width(40);
            // 分数（未录用 '—'）
            Text.textAlign(TextAlign.End);
        }, Text);
        // 分数（未录用 '—'）
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Blank.create();
            Blank.layoutWeight(1);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 提交 + 订正 两个状态徽章
            Row.create({ space: Space.S2 });
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new StatusBadge(this, { text: this.data.status, kind: 'submit' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Rows.ets", line: 55, col: 9 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            text: this.data.status,
                            kind: 'submit'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        text: this.data.status, kind: 'submit'
                    });
                }
            }, { name: "StatusBadge" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new StatusBadge(this, { text: this.data.correctionStatus, kind: 'correction' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Rows.ets", line: 56, col: 9 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            text: this.data.correctionStatus,
                            kind: 'correction'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        text: this.data.correctionStatus, kind: 'correction'
                    });
                }
            }, { name: "StatusBadge" });
        }
        // 提交 + 订正 两个状态徽章
        Row.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
export class TimelineItem extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__data = new SynchedPropertyObjectOneWayPU(params.data, this, "data");
        this.__isLast = new SynchedPropertySimpleOneWayPU(params.isLast, this, "isLast");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: TimelineItem_Params) {
        if (params.data === undefined) {
            this.__data.set(emptyStudentRecord());
        }
        if (params.isLast === undefined) {
            this.__isLast.set(false);
        }
    }
    updateStateVars(params: TimelineItem_Params) {
        this.__data.reset(params.data);
        this.__isLast.reset(params.isLast);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__data.purgeDependencyOnElmtId(rmElmtId);
        this.__isLast.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__data.aboutToBeDeleted();
        this.__isLast.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __data: SynchedPropertySimpleOneWayPU<StudentRecord>;
    get data() {
        return this.__data.get();
    }
    set data(newValue: StudentRecord) {
        this.__data.set(newValue);
    }
    /** 是否为最后一项（隐藏连接线） */
    private __isLast: SynchedPropertySimpleOneWayPU<boolean>;
    get isLast() {
        return this.__isLast.get();
    }
    set isLast(newValue: boolean) {
        this.__isLast.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
            Row.alignItems(VerticalAlign.Top);
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 左列：日期 + 学科 ──
            Column.create({ space: 2 });
            // ── 左列：日期 + 学科 ──
            Column.alignItems(HorizontalAlign.End);
            // ── 左列：日期 + 学科 ──
            Column.width(48);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.data.date);
            Text.fontSize(TypeScale.LABEL_MD);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.data.subject);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        // ── 左列：日期 + 学科 ──
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 连接线 + 圆点 ──
            Column.create({ space: 0 });
            // ── 连接线 + 圆点 ──
            Column.width(8);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width(1);
            Row.height(Space.S2);
            Row.backgroundColor(Skeleton.BORDER);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width(7);
            Row.height(7);
            Row.backgroundColor(dotColor(this.data.status));
            Row.borderRadius(Radius.FULL);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (!this.isLast) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Row.create();
                        Row.width(1);
                        Row.layoutWeight(1);
                        Row.backgroundColor(Skeleton.BORDER);
                    }, Row);
                    Row.pop();
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                });
            }
        }, If);
        If.pop();
        // ── 连接线 + 圆点 ──
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 右列：标题 + 状态 + 分数 ──
            Row.create({ space: Space.S2 });
            // ── 右列：标题 + 状态 + 分数 ──
            Row.alignItems(VerticalAlign.Center);
            // ── 右列：标题 + 状态 + 分数 ──
            Row.layoutWeight(1);
            // ── 右列：标题 + 状态 + 分数 ──
            Row.padding({ bottom: Space.S4 });
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.data.title);
            Text.fontSize(TypeScale.BODY_MD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
            Text.maxLines(1);
            Text.textOverflow({ overflow: TextOverflow.Ellipsis });
        }, Text);
        Text.pop();
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new StatusBadge(this, { text: this.data.status, kind: 'submit' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Rows.ets", line: 117, col: 11 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            text: this.data.status,
                            kind: 'submit'
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        text: this.data.status, kind: 'submit'
                    });
                }
            }, { name: "StatusBadge" });
        }
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            // 分数右对齐；未交不显示分数
            if (this.data.status !== '未交') {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Text.create(this.data.score);
                        Text.fontSize(TypeScale.TITLE_SM);
                        Text.fontWeight(Weight.MEDIUM);
                        Text.fontColor(Skeleton.TEXT_PRIMARY);
                    }, Text);
                    Text.pop();
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                });
            }
        }, If);
        If.pop();
        // ── 右列：标题 + 状态 + 分数 ──
        Row.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
/** 时间轴圆点色：未交红 / 补交黄 / 其余绿 */
function dotColor(status: string): string {
    if (status === '未交') {
        return correctionColor('二次订正'); // 红
    }
    if (status === '补交') {
        return correctionColor('待订正'); // 黄
    }
    return correctionColor('已订正'); // 绿
}
