if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface Segment_Params {
    count?: number;
    color?: string;
}
interface AssignmentCard_Params {
    pathStack?: NavPathStack;
    data?: AssignmentSummary;
}
interface AlertCard_Params {
    pathStack?: NavPathStack;
    item?: AlertItem;
}
interface StudentCard_Params {
    pathStack?: NavPathStack;
    studentId?: number;
    name?: string;
    studentNumber?: string;
    reason?: string;
    severity?: Severity;
}
import { Skeleton, Space, Radius, TypeScale, Weight, Level, levelColor, correctionColor } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { emptyAlertItem, emptyAssignmentSummary } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import type { AlertItem, AssignmentSummary, Severity } from "@bundle:com.drafftink.homework/entry/ets/common/Models";
import { Tag, ProgressRow, SeverityBadge } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { pushStudentDetail, pushAssignmentDetail } from "@bundle:com.drafftink.homework/entry/ets/common/Nav";
export class StudentCard extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__studentId = new SynchedPropertySimpleOneWayPU(params.studentId, this, "studentId");
        this.__name = new SynchedPropertySimpleOneWayPU(params.name, this, "name");
        this.__studentNumber = new SynchedPropertySimpleOneWayPU(params.studentNumber, this, "studentNumber");
        this.__reason = new SynchedPropertySimpleOneWayPU(params.reason, this, "reason");
        this.__severity = new SynchedPropertySimpleOneWayPU(params.severity, this, "severity");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: StudentCard_Params) {
        if (params.studentId === undefined) {
            this.__studentId.set(0);
        }
        if (params.name === undefined) {
            this.__name.set('');
        }
        if (params.studentNumber === undefined) {
            this.__studentNumber.set('');
        }
        if (params.reason === undefined) {
            this.__reason.set('');
        }
        if (params.severity === undefined) {
            this.__severity.set('Medium');
        }
    }
    updateStateVars(params: StudentCard_Params) {
        this.__studentId.reset(params.studentId);
        this.__name.reset(params.name);
        this.__studentNumber.reset(params.studentNumber);
        this.__reason.reset(params.reason);
        this.__severity.reset(params.severity);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__pathStack.purgeDependencyOnElmtId(rmElmtId);
        this.__studentId.purgeDependencyOnElmtId(rmElmtId);
        this.__name.purgeDependencyOnElmtId(rmElmtId);
        this.__studentNumber.purgeDependencyOnElmtId(rmElmtId);
        this.__reason.purgeDependencyOnElmtId(rmElmtId);
        this.__severity.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__pathStack.aboutToBeDeleted();
        this.__studentId.aboutToBeDeleted();
        this.__name.aboutToBeDeleted();
        this.__studentNumber.aboutToBeDeleted();
        this.__reason.aboutToBeDeleted();
        this.__severity.aboutToBeDeleted();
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
    private __studentId: SynchedPropertySimpleOneWayPU<number>;
    get studentId() {
        return this.__studentId.get();
    }
    set studentId(newValue: number) {
        this.__studentId.set(newValue);
    }
    private __name: SynchedPropertySimpleOneWayPU<string>;
    get name() {
        return this.__name.get();
    }
    set name(newValue: string) {
        this.__name.set(newValue);
    }
    private __studentNumber: SynchedPropertySimpleOneWayPU<string>;
    get studentNumber() {
        return this.__studentNumber.get();
    }
    set studentNumber(newValue: string) {
        this.__studentNumber.set(newValue);
    }
    private __reason: SynchedPropertySimpleOneWayPU<string>;
    get reason() {
        return this.__reason.get();
    }
    set reason(newValue: string) {
        this.__reason.set(newValue);
    }
    private __severity: SynchedPropertySimpleOneWayPU<Severity>;
    get severity() {
        return this.__severity.get();
    }
    set severity(newValue: Severity) {
        this.__severity.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
            Row.padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 });
            Row.backgroundColor(Skeleton.PANEL);
            Row.borderRadius(Radius.LG);
            Row.onClick(() => {
                pushStudentDetail(this.pathStack, this.studentId);
            });
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width(3);
            Row.height(36);
            Row.backgroundColor(levelColor(this.severity));
            Row.borderRadius(Radius.SM);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create({ space: Space.S2 });
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.name);
            Text.fontSize(TypeScale.TITLE_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.studentNumber);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.reason);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
            Text.maxLines(2);
            Text.textOverflow({ overflow: TextOverflow.Ellipsis });
        }, Text);
        Text.pop();
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('›');
            Text.fontSize(TypeScale.TITLE_MD);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
export class AlertCard extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__item = new SynchedPropertyObjectOneWayPU(params.item, this, "item");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: AlertCard_Params) {
        if (params.item === undefined) {
            this.__item.set(emptyAlertItem());
        }
    }
    updateStateVars(params: AlertCard_Params) {
        this.__item.reset(params.item);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__pathStack.purgeDependencyOnElmtId(rmElmtId);
        this.__item.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__pathStack.aboutToBeDeleted();
        this.__item.aboutToBeDeleted();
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
    private __item: SynchedPropertySimpleOneWayPU<AlertItem>;
    get item() {
        return this.__item.get();
    }
    set item(newValue: AlertItem) {
        this.__item.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S3 });
            Column.alignItems(HorizontalAlign.Start);
            Column.width('100%');
            Column.padding({ left: Space.S4, right: Space.S4, top: Space.S4, bottom: Space.S4 });
            Column.backgroundColor(Skeleton.PANEL);
            Column.borderRadius(Radius.LG);
            Column.onClick(() => {
                pushStudentDetail(this.pathStack, this.item.studentId);
            });
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 顶行：学生 + 严重度 ──
            Row.create({ space: Space.S2 });
            // ── 顶行：学生 + 严重度 ──
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.item.studentName);
            Text.fontSize(TypeScale.TITLE_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.item.studentNumber);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
            Text.layoutWeight(1);
        }, Text);
        Text.pop();
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new SeverityBadge(this, { severity: this.item.severity }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 84, col: 9 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            severity: this.item.severity
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        severity: this.item.severity
                    });
                }
            }, { name: "SeverityBadge" });
        }
        // ── 顶行：学生 + 严重度 ──
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 原因 ──
            Text.create(this.item.reason);
            // ── 原因 ──
            Text.fontSize(TypeScale.BODY_MD);
            // ── 原因 ──
            Text.fontColor(Skeleton.TEXT_PRIMARY);
            // ── 原因 ──
            Text.width('100%');
        }, Text);
        // ── 原因 ──
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 类别标签（🔴 缺交预警 等） ──
            Row.create({ space: Space.S2 });
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(`${levelDotOf(this.item.severity)} ${this.item.category}`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(levelColor(this.item.severity));
        }, Text);
        Text.pop();
        // ── 类别标签（🔴 缺交预警 等） ──
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 底行：学科 · 类型 · 时间 ──
            Row.create({ space: Space.S2 });
            // ── 底行：学科 · 类型 · 时间 ──
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new Tag(this, { text: this.item.subject }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 103, col: 9 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            text: this.item.subject
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        text: this.item.subject
                    });
                }
            }, { name: "Tag" });
        }
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(`· ${this.item.examType}`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Blank.create();
            Blank.layoutWeight(1);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.item.createdAt);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        // ── 底行：学科 · 类型 · 时间 ──
        Row.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
function levelDotOf(sev: Severity): string {
    if (sev === 'High') {
        return '🔴';
    }
    if (sev === 'Medium') {
        return '🟠';
    }
    return '🟡';
}
export class AssignmentCard extends ViewPU {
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
    setInitiallyProvidedValue(params: AssignmentCard_Params) {
        if (params.data === undefined) {
            this.__data.set(emptyAssignmentSummary());
        }
    }
    updateStateVars(params: AssignmentCard_Params) {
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
    private __data: SynchedPropertySimpleOneWayPU<AssignmentSummary>;
    get data() {
        return this.__data.get();
    }
    set data(newValue: AssignmentSummary) {
        this.__data.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S3 });
            Column.alignItems(HorizontalAlign.Start);
            Column.width('100%');
            Column.padding({ left: Space.S4, right: Space.S4, top: Space.S4, bottom: Space.S4 });
            Column.backgroundColor(Skeleton.PANEL);
            Column.borderRadius(Radius.LG);
            Column.onClick(() => {
                pushAssignmentDetail(this.pathStack, this.data.id);
            });
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 卡头：标题 + 学科标签 + 箭头 ──
            Row.create({ space: Space.S2 });
            // ── 卡头：标题 + 学科标签 + 箭头 ──
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.data.title);
            Text.fontSize(TypeScale.TITLE_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
            Text.maxLines(1);
            Text.textOverflow({ overflow: TextOverflow.Ellipsis });
            Text.layoutWeight(1);
        }, Text);
        Text.pop();
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new Tag(this, { text: this.data.subject, color: Skeleton.ACCENT }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 153, col: 9 });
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
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('›');
            Text.fontSize(TypeScale.TITLE_MD);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        // ── 卡头：标题 + 学科标签 + 箭头 ──
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 元信息：日期 · 类型 ──
            Row.create({ space: Space.S2 });
            // ── 元信息：日期 · 类型 ──
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.data.date);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(`· ${this.data.examType}`);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        // ── 元信息：日期 · 类型 ──
        Row.pop();
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new 
                    // ── 提交进度 ──
                    ProgressRow(this, {
                        label: '提交',
                        done: this.data.submitted,
                        total: this.data.totalStudents,
                        color: this.data.missing > 0 ? Level.OK : Level.OK
                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 172, col: 7 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            label: '提交',
                            done: this.data.submitted,
                            total: this.data.totalStudents,
                            color: this.data.missing > 0 ? Level.OK : Level.OK
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        label: '提交',
                        done: this.data.submitted,
                        total: this.data.totalStudents,
                        color: this.data.missing > 0 ? Level.OK : Level.OK
                    });
                }
            }, { name: "ProgressRow" });
        }
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 订正进度 + 分段条 ──
            Row.create({ space: Space.S2 });
            // ── 订正进度 + 分段条 ──
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('订正');
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 订正三段：已订正 / 待订正 / 二次订正
            Row.create();
            // 订正三段：已订正 / 待订正 / 二次订正
            Row.height(4);
            // 订正三段：已订正 / 待订正 / 二次订正
            Row.layoutWeight(1);
            // 订正三段：已订正 / 待订正 / 二次订正
            Row.borderRadius(Radius.FULL);
            // 订正三段：已订正 / 待订正 / 二次订正
            Row.clip(true);
        }, Row);
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new Segment(this, { count: this.data.correctionDone, color: correctionColor('已订正') }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 186, col: 11 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            count: this.data.correctionDone,
                            color: correctionColor('已订正')
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        count: this.data.correctionDone, color: correctionColor('已订正')
                    });
                }
            }, { name: "Segment" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new Segment(this, { count: this.data.correctionPending, color: correctionColor('待订正') }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 187, col: 11 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            count: this.data.correctionPending,
                            color: correctionColor('待订正')
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        count: this.data.correctionPending, color: correctionColor('待订正')
                    });
                }
            }, { name: "Segment" });
        }
        {
            this.observeComponentCreation2((elmtId, isInitialRender) => {
                if (isInitialRender) {
                    let componentCall = new Segment(this, { count: this.data.correctionRe, color: correctionColor('二次订正') }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 188, col: 11 });
                    ViewPU.create(componentCall);
                    let paramsLambda = () => {
                        return {
                            count: this.data.correctionRe,
                            color: correctionColor('二次订正')
                        };
                    };
                    componentCall.paramsGenerator_ = paramsLambda;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(elmtId, {
                        count: this.data.correctionRe, color: correctionColor('二次订正')
                    });
                }
            }, { name: "Segment" });
        }
        // 订正三段：已订正 / 待订正 / 二次订正
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Blank.create();
            Blank.width(Space.S2);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(`${this.data.correctionDone}/${this.data.submitted}`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        // ── 订正进度 + 分段条 ──
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            // ── 订正待办提示（有待订正/二次订正才显示） ──
            if (this.data.correctionPending > 0 || this.data.correctionRe > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Row.create({ space: Space.S2 });
                        Row.width('100%');
                    }, Row);
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        If.create();
                        if (this.data.correctionPending > 0) {
                            this.ifElseBranchUpdateFunction(0, () => {
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
                                    Text.create(`待${this.data.correctionPending}`);
                                    Text.fontSize(TypeScale.LABEL_SM);
                                    Text.fontColor(correctionColor('待订正'));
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
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        If.create();
                        if (this.data.correctionRe > 0) {
                            this.ifElseBranchUpdateFunction(0, () => {
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
                                    Text.create(`· 二订${this.data.correctionRe}`);
                                    Text.fontSize(TypeScale.LABEL_SM);
                                    Text.fontColor(correctionColor('二次订正'));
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
                    Row.pop();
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
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
class Segment extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__count = new SynchedPropertySimpleOneWayPU(params.count, this, "count");
        this.__color = new SynchedPropertySimpleOneWayPU(params.color, this, "color");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: Segment_Params) {
        if (params.count === undefined) {
            this.__count.set(0);
        }
        if (params.color === undefined) {
            this.__color.set(Skeleton.BORDER);
        }
    }
    updateStateVars(params: Segment_Params) {
        this.__count.reset(params.count);
        this.__color.reset(params.color);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__count.purgeDependencyOnElmtId(rmElmtId);
        this.__color.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__count.aboutToBeDeleted();
        this.__color.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __count: SynchedPropertySimpleOneWayPU<number>;
    get count() {
        return this.__count.get();
    }
    set count(newValue: number) {
        this.__count.set(newValue);
    }
    private __color: SynchedPropertySimpleOneWayPU<string>;
    get color() {
        return this.__color.get();
    }
    set color(newValue: string) {
        this.__color.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (this.count > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Row.create();
                        Row.layoutWeight(this.count);
                        Row.height('100%');
                        Row.backgroundColor(this.color);
                    }, Row);
                    Row.pop();
                });
            }
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Row.create();
                        Row.layoutWeight(0.0001);
                        Row.height('100%');
                    }, Row);
                    Row.pop();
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
}
