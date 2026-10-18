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
    constructor(d10, e10, f10, g10 = -1, h10 = undefined, i10) {
        super(d10, f10, g10, i10);
        if (typeof h10 === "function") {
            this.paramsGenerator_ = h10;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__studentId = new SynchedPropertySimpleOneWayPU(e10.studentId, this, "studentId");
        this.__name = new SynchedPropertySimpleOneWayPU(e10.name, this, "name");
        this.__studentNumber = new SynchedPropertySimpleOneWayPU(e10.studentNumber, this, "studentNumber");
        this.__reason = new SynchedPropertySimpleOneWayPU(e10.reason, this, "reason");
        this.__severity = new SynchedPropertySimpleOneWayPU(e10.severity, this, "severity");
        this.setInitiallyProvidedValue(e10);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(c10: StudentCard_Params) {
        if (c10.studentId === undefined) {
            this.__studentId.set(0);
        }
        if (c10.name === undefined) {
            this.__name.set('');
        }
        if (c10.studentNumber === undefined) {
            this.__studentNumber.set('');
        }
        if (c10.reason === undefined) {
            this.__reason.set('');
        }
        if (c10.severity === undefined) {
            this.__severity.set('Medium');
        }
    }
    updateStateVars(b10: StudentCard_Params) {
        this.__studentId.reset(b10.studentId);
        this.__name.reset(b10.name);
        this.__studentNumber.reset(b10.studentNumber);
        this.__reason.reset(b10.reason);
        this.__severity.reset(b10.severity);
    }
    purgeVariableDependenciesOnElmtId(a10) {
        this.__pathStack.purgeDependencyOnElmtId(a10);
        this.__studentId.purgeDependencyOnElmtId(a10);
        this.__name.purgeDependencyOnElmtId(a10);
        this.__studentNumber.purgeDependencyOnElmtId(a10);
        this.__reason.purgeDependencyOnElmtId(a10);
        this.__severity.purgeDependencyOnElmtId(a10);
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
    set pathStack(z9: NavPathStack) {
        this.__pathStack.set(z9);
    }
    private __studentId: SynchedPropertySimpleOneWayPU<number>;
    get studentId() {
        return this.__studentId.get();
    }
    set studentId(y9: number) {
        this.__studentId.set(y9);
    }
    private __name: SynchedPropertySimpleOneWayPU<string>;
    get name() {
        return this.__name.get();
    }
    set name(x9: string) {
        this.__name.set(x9);
    }
    private __studentNumber: SynchedPropertySimpleOneWayPU<string>;
    get studentNumber() {
        return this.__studentNumber.get();
    }
    set studentNumber(w9: string) {
        this.__studentNumber.set(w9);
    }
    private __reason: SynchedPropertySimpleOneWayPU<string>;
    get reason() {
        return this.__reason.get();
    }
    set reason(v9: string) {
        this.__reason.set(v9);
    }
    private __severity: SynchedPropertySimpleOneWayPU<Severity>;
    get severity() {
        return this.__severity.get();
    }
    set severity(u9: Severity) {
        this.__severity.set(u9);
    }
    initialRender() {
        this.observeComponentCreation2((s9, t9) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
            Row.padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 });
            Row.backgroundColor(Skeleton.PANEL);
            Row.borderRadius(Radius.LG);
            Row.onClick(() => {
                pushStudentDetail(this.pathStack, this.studentId);
            });
        }, Row);
        this.observeComponentCreation2((q9, r9) => {
            Row.create();
            Row.width(3);
            Row.height(36);
            Row.backgroundColor(levelColor(this.severity));
            Row.borderRadius(Radius.SM);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((o9, p9) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((m9, n9) => {
            Row.create({ space: Space.S2 });
        }, Row);
        this.observeComponentCreation2((k9, l9) => {
            Text.create(this.name);
            Text.fontSize(TypeScale.TITLE_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((i9, j9) => {
            Text.create(this.studentNumber);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
        this.observeComponentCreation2((g9, h9) => {
            Text.create(this.reason);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
            Text.maxLines(2);
            Text.textOverflow({ overflow: TextOverflow.Ellipsis });
        }, Text);
        Text.pop();
        Column.pop();
        this.observeComponentCreation2((e9, f9) => {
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
    public __resetStateVarsOnReuse__Internal(d9: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
export class AlertCard extends ViewPU {
    constructor(x8, y8, z8, a9 = -1, b9 = undefined, c9) {
        super(x8, z8, a9, c9);
        if (typeof b9 === "function") {
            this.paramsGenerator_ = b9;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__item = new SynchedPropertyObjectOneWayPU(y8.item, this, "item");
        this.setInitiallyProvidedValue(y8);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(w8: AlertCard_Params) {
        if (w8.item === undefined) {
            this.__item.set(emptyAlertItem());
        }
    }
    updateStateVars(v8: AlertCard_Params) {
        this.__item.reset(v8.item);
    }
    purgeVariableDependenciesOnElmtId(u8) {
        this.__pathStack.purgeDependencyOnElmtId(u8);
        this.__item.purgeDependencyOnElmtId(u8);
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
    set pathStack(t8: NavPathStack) {
        this.__pathStack.set(t8);
    }
    private __item: SynchedPropertySimpleOneWayPU<AlertItem>;
    get item() {
        return this.__item.get();
    }
    set item(s8: AlertItem) {
        this.__item.set(s8);
    }
    initialRender() {
        this.observeComponentCreation2((q8, r8) => {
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
        this.observeComponentCreation2((o8, p8) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((m8, n8) => {
            Text.create(this.item.studentName);
            Text.fontSize(TypeScale.TITLE_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((k8, l8) => {
            Text.create(this.item.studentNumber);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
            Text.layoutWeight(1);
        }, Text);
        Text.pop();
        {
            this.observeComponentCreation2((g8, h8) => {
                if (h8) {
                    let i8 = new SeverityBadge(this, { severity: this.item.severity }, undefined, g8, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 84, col: 9 });
                    ViewPU.create(i8);
                    let j8 = () => {
                        return {
                            severity: this.item.severity
                        };
                    };
                    i8.paramsGenerator_ = j8;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(g8, {
                        severity: this.item.severity
                    });
                }
            }, { name: "SeverityBadge" });
        }
        Row.pop();
        this.observeComponentCreation2((e8, f8) => {
            Text.create(this.item.reason);
            Text.fontSize(TypeScale.BODY_MD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
            Text.width('100%');
        }, Text);
        Text.pop();
        this.observeComponentCreation2((c8, d8) => {
            Row.create({ space: Space.S2 });
        }, Row);
        this.observeComponentCreation2((a8, b8) => {
            Text.create(`${levelDotOf(this.item.severity)} ${this.item.category}`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(levelColor(this.item.severity));
        }, Text);
        Text.pop();
        Row.pop();
        this.observeComponentCreation2((y7, z7) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        {
            this.observeComponentCreation2((u7, v7) => {
                if (v7) {
                    let w7 = new Tag(this, { text: this.item.subject }, undefined, u7, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 103, col: 9 });
                    ViewPU.create(w7);
                    let x7 = () => {
                        return {
                            text: this.item.subject
                        };
                    };
                    w7.paramsGenerator_ = x7;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(u7, {
                        text: this.item.subject
                    });
                }
            }, { name: "Tag" });
        }
        this.observeComponentCreation2((s7, t7) => {
            Text.create(`· ${this.item.examType}`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((q7, r7) => {
            Blank.create();
            Blank.layoutWeight(1);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((o7, p7) => {
            Text.create(this.item.createdAt);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(n7: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
function levelDotOf(m7: Severity): string {
    if (m7 === 'High') {
        return '🔴';
    }
    if (m7 === 'Medium') {
        return '🟠';
    }
    return '🟡';
}
export class AssignmentCard extends ViewPU {
    constructor(g7, h7, i7, j7 = -1, k7 = undefined, l7) {
        super(g7, i7, j7, l7);
        if (typeof k7 === "function") {
            this.paramsGenerator_ = k7;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__data = new SynchedPropertyObjectOneWayPU(h7.data, this, "data");
        this.setInitiallyProvidedValue(h7);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(f7: AssignmentCard_Params) {
        if (f7.data === undefined) {
            this.__data.set(emptyAssignmentSummary());
        }
    }
    updateStateVars(e7: AssignmentCard_Params) {
        this.__data.reset(e7.data);
    }
    purgeVariableDependenciesOnElmtId(d7) {
        this.__pathStack.purgeDependencyOnElmtId(d7);
        this.__data.purgeDependencyOnElmtId(d7);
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
    set pathStack(c7: NavPathStack) {
        this.__pathStack.set(c7);
    }
    private __data: SynchedPropertySimpleOneWayPU<AssignmentSummary>;
    get data() {
        return this.__data.get();
    }
    set data(b7: AssignmentSummary) {
        this.__data.set(b7);
    }
    initialRender() {
        this.observeComponentCreation2((z6, a7) => {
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
        this.observeComponentCreation2((x6, y6) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((v6, w6) => {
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
            this.observeComponentCreation2((r6, s6) => {
                if (s6) {
                    let t6 = new Tag(this, { text: this.data.subject, color: Skeleton.ACCENT }, undefined, r6, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 153, col: 9 });
                    ViewPU.create(t6);
                    let u6 = () => {
                        return {
                            text: this.data.subject,
                            color: Skeleton.ACCENT
                        };
                    };
                    t6.paramsGenerator_ = u6;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(r6, {
                        text: this.data.subject, color: Skeleton.ACCENT
                    });
                }
            }, { name: "Tag" });
        }
        this.observeComponentCreation2((p6, q6) => {
            Text.create('›');
            Text.fontSize(TypeScale.TITLE_MD);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
        this.observeComponentCreation2((n6, o6) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((l6, m6) => {
            Text.create(this.data.date);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((j6, k6) => {
            Text.create(`· ${this.data.examType}`);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
        {
            this.observeComponentCreation2((f6, g6) => {
                if (g6) {
                    let h6 = new ProgressRow(this, {
                        label: '提交',
                        done: this.data.submitted,
                        total: this.data.totalStudents,
                        color: this.data.missing > 0 ? Level.OK : Level.OK
                    }, undefined, f6, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 172, col: 7 });
                    ViewPU.create(h6);
                    let i6 = () => {
                        return {
                            label: '提交',
                            done: this.data.submitted,
                            total: this.data.totalStudents,
                            color: this.data.missing > 0 ? Level.OK : Level.OK
                        };
                    };
                    h6.paramsGenerator_ = i6;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(f6, {
                        label: '提交',
                        done: this.data.submitted,
                        total: this.data.totalStudents,
                        color: this.data.missing > 0 ? Level.OK : Level.OK
                    });
                }
            }, { name: "ProgressRow" });
        }
        this.observeComponentCreation2((d6, e6) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((b6, c6) => {
            Text.create('订正');
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((z5, a6) => {
            Row.create();
            Row.height(4);
            Row.layoutWeight(1);
            Row.borderRadius(Radius.FULL);
            Row.clip(true);
        }, Row);
        {
            this.observeComponentCreation2((v5, w5) => {
                if (w5) {
                    let x5 = new Segment(this, { count: this.data.correctionDone, color: correctionColor('已订正') }, undefined, v5, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 186, col: 11 });
                    ViewPU.create(x5);
                    let y5 = () => {
                        return {
                            count: this.data.correctionDone,
                            color: correctionColor('已订正')
                        };
                    };
                    x5.paramsGenerator_ = y5;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(v5, {
                        count: this.data.correctionDone, color: correctionColor('已订正')
                    });
                }
            }, { name: "Segment" });
        }
        {
            this.observeComponentCreation2((r5, s5) => {
                if (s5) {
                    let t5 = new Segment(this, { count: this.data.correctionPending, color: correctionColor('待订正') }, undefined, r5, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 187, col: 11 });
                    ViewPU.create(t5);
                    let u5 = () => {
                        return {
                            count: this.data.correctionPending,
                            color: correctionColor('待订正')
                        };
                    };
                    t5.paramsGenerator_ = u5;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(r5, {
                        count: this.data.correctionPending, color: correctionColor('待订正')
                    });
                }
            }, { name: "Segment" });
        }
        {
            this.observeComponentCreation2((n5, o5) => {
                if (o5) {
                    let p5 = new Segment(this, { count: this.data.correctionRe, color: correctionColor('二次订正') }, undefined, n5, () => { }, { page: "entry/src/main/ets/components/Cards.ets", line: 188, col: 11 });
                    ViewPU.create(p5);
                    let q5 = () => {
                        return {
                            count: this.data.correctionRe,
                            color: correctionColor('二次订正')
                        };
                    };
                    p5.paramsGenerator_ = q5;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(n5, {
                        count: this.data.correctionRe, color: correctionColor('二次订正')
                    });
                }
            }, { name: "Segment" });
        }
        Row.pop();
        this.observeComponentCreation2((l5, m5) => {
            Blank.create();
            Blank.width(Space.S2);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((j5, k5) => {
            Text.create(`${this.data.correctionDone}/${this.data.submitted}`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
        this.observeComponentCreation2((x4, y4) => {
            If.create();
            if (this.data.correctionPending > 0 || this.data.correctionRe > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((h5, i5) => {
                        Row.create({ space: Space.S2 });
                        Row.width('100%');
                    }, Row);
                    this.observeComponentCreation2((d5, e5) => {
                        If.create();
                        if (this.data.correctionPending > 0) {
                            this.ifElseBranchUpdateFunction(0, () => {
                                this.observeComponentCreation2((f5, g5) => {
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
                    this.observeComponentCreation2((z4, a5) => {
                        If.create();
                        if (this.data.correctionRe > 0) {
                            this.ifElseBranchUpdateFunction(0, () => {
                                this.observeComponentCreation2((b5, c5) => {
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
    public __resetStateVarsOnReuse__Internal(w4: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
class Segment extends ViewPU {
    constructor(q4, r4, s4, t4 = -1, u4 = undefined, v4) {
        super(q4, s4, t4, v4);
        if (typeof u4 === "function") {
            this.paramsGenerator_ = u4;
        }
        this.__count = new SynchedPropertySimpleOneWayPU(r4.count, this, "count");
        this.__color = new SynchedPropertySimpleOneWayPU(r4.color, this, "color");
        this.setInitiallyProvidedValue(r4);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(p4: Segment_Params) {
        if (p4.count === undefined) {
            this.__count.set(0);
        }
        if (p4.color === undefined) {
            this.__color.set(Skeleton.BORDER);
        }
    }
    updateStateVars(o4: Segment_Params) {
        this.__count.reset(o4.count);
        this.__color.reset(o4.color);
    }
    purgeVariableDependenciesOnElmtId(n4) {
        this.__count.purgeDependencyOnElmtId(n4);
        this.__color.purgeDependencyOnElmtId(n4);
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
    set count(m4: number) {
        this.__count.set(m4);
    }
    private __color: SynchedPropertySimpleOneWayPU<string>;
    get color() {
        return this.__color.get();
    }
    set color(l4: string) {
        this.__color.set(l4);
    }
    initialRender() {
        this.observeComponentCreation2((f4, g4) => {
            If.create();
            if (this.count > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((j4, k4) => {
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
                    this.observeComponentCreation2((h4, i4) => {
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
    public __resetStateVarsOnReuse__Internal(e4: Object): void {
    }
}
