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
    constructor(o22, p22, q22, r22 = -1, s22 = undefined, t22) {
        super(o22, q22, r22, t22);
        if (typeof s22 === "function") {
            this.paramsGenerator_ = s22;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__data = new SynchedPropertyObjectOneWayPU(p22.data, this, "data");
        this.setInitiallyProvidedValue(p22);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(n22: StudentRow_Params) {
        if (n22.data === undefined) {
            this.__data.set(emptySubmissionDetail());
        }
    }
    updateStateVars(m22: StudentRow_Params) {
        this.__data.reset(m22.data);
    }
    purgeVariableDependenciesOnElmtId(l22) {
        this.__pathStack.purgeDependencyOnElmtId(l22);
        this.__data.purgeDependencyOnElmtId(l22);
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
    set pathStack(k22: NavPathStack) {
        this.__pathStack.set(k22);
    }
    private __data: SynchedPropertySimpleOneWayPU<SubmissionDetail>;
    get data() {
        return this.__data.get();
    }
    set data(j22: SubmissionDetail) {
        this.__data.set(j22);
    }
    initialRender() {
        this.observeComponentCreation2((h22, i22) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
            Row.padding({ top: Space.S3, bottom: Space.S3 });
            Row.onClick(() => {
                pushStudentDetail(this.pathStack, this.data.studentId);
            });
        }, Row);
        this.observeComponentCreation2((f22, g22) => {
            Row.create();
            Row.width(this.data.topSeverity ? 3 : 0);
            Row.height(32);
            Row.backgroundColor(this.data.topSeverity ? levelColor(this.data.topSeverity) : 'transparent');
            Row.borderRadius(Radius.SM);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((d22, e22) => {
            Column.create({ space: 2 });
            Column.alignItems(HorizontalAlign.Start);
            Column.width(72);
        }, Column);
        this.observeComponentCreation2((b22, c22) => {
            Text.create(this.data.studentName);
            Text.fontSize(TypeScale.BODY_MD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((z21, a22) => {
            Text.create(this.data.studentNumber);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Column.pop();
        this.observeComponentCreation2((x21, y21) => {
            Text.create(this.data.score);
            Text.fontSize(TypeScale.TITLE_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(this.data.score === '—' ? Skeleton.TEXT_MUTED : Skeleton.TEXT_PRIMARY);
            Text.width(40);
            Text.textAlign(TextAlign.End);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((v21, w21) => {
            Blank.create();
            Blank.layoutWeight(1);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((t21, u21) => {
            Row.create({ space: Space.S2 });
        }, Row);
        {
            this.observeComponentCreation2((p21, q21) => {
                if (q21) {
                    let r21 = new StatusBadge(this, { text: this.data.status, kind: 'submit' }, undefined, p21, () => { }, { page: "entry/src/main/ets/components/Rows.ets", line: 55, col: 9 });
                    ViewPU.create(r21);
                    let s21 = () => {
                        return {
                            text: this.data.status,
                            kind: 'submit'
                        };
                    };
                    r21.paramsGenerator_ = s21;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(p21, {
                        text: this.data.status, kind: 'submit'
                    });
                }
            }, { name: "StatusBadge" });
        }
        {
            this.observeComponentCreation2((l21, m21) => {
                if (m21) {
                    let n21 = new StatusBadge(this, { text: this.data.correctionStatus, kind: 'correction' }, undefined, l21, () => { }, { page: "entry/src/main/ets/components/Rows.ets", line: 56, col: 9 });
                    ViewPU.create(n21);
                    let o21 = () => {
                        return {
                            text: this.data.correctionStatus,
                            kind: 'correction'
                        };
                    };
                    n21.paramsGenerator_ = o21;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(l21, {
                        text: this.data.correctionStatus, kind: 'correction'
                    });
                }
            }, { name: "StatusBadge" });
        }
        Row.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(k21: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
export class TimelineItem extends ViewPU {
    constructor(e21, f21, g21, h21 = -1, i21 = undefined, j21) {
        super(e21, g21, h21, j21);
        if (typeof i21 === "function") {
            this.paramsGenerator_ = i21;
        }
        this.__data = new SynchedPropertyObjectOneWayPU(f21.data, this, "data");
        this.__isLast = new SynchedPropertySimpleOneWayPU(f21.isLast, this, "isLast");
        this.setInitiallyProvidedValue(f21);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(d21: TimelineItem_Params) {
        if (d21.data === undefined) {
            this.__data.set(emptyStudentRecord());
        }
        if (d21.isLast === undefined) {
            this.__isLast.set(false);
        }
    }
    updateStateVars(c21: TimelineItem_Params) {
        this.__data.reset(c21.data);
        this.__isLast.reset(c21.isLast);
    }
    purgeVariableDependenciesOnElmtId(b21) {
        this.__data.purgeDependencyOnElmtId(b21);
        this.__isLast.purgeDependencyOnElmtId(b21);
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
    set data(a21: StudentRecord) {
        this.__data.set(a21);
    }
    private __isLast: SynchedPropertySimpleOneWayPU<boolean>;
    get isLast() {
        return this.__isLast.get();
    }
    set isLast(z20: boolean) {
        this.__isLast.set(z20);
    }
    initialRender() {
        this.observeComponentCreation2((x20, y20) => {
            Row.create({ space: Space.S3 });
            Row.width('100%');
            Row.alignItems(VerticalAlign.Top);
        }, Row);
        this.observeComponentCreation2((v20, w20) => {
            Column.create({ space: 2 });
            Column.alignItems(HorizontalAlign.End);
            Column.width(48);
        }, Column);
        this.observeComponentCreation2((t20, u20) => {
            Text.create(this.data.date);
            Text.fontSize(TypeScale.LABEL_MD);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((r20, s20) => {
            Text.create(this.data.subject);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Column.pop();
        this.observeComponentCreation2((p20, q20) => {
            Column.create({ space: 0 });
            Column.width(8);
        }, Column);
        this.observeComponentCreation2((n20, o20) => {
            Row.create();
            Row.width(1);
            Row.height(Space.S2);
            Row.backgroundColor(Skeleton.BORDER);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((l20, m20) => {
            Row.create();
            Row.width(7);
            Row.height(7);
            Row.backgroundColor(dotColor(this.data.status));
            Row.borderRadius(Radius.FULL);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((h20, i20) => {
            If.create();
            if (!this.isLast) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((j20, k20) => {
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
        Column.pop();
        this.observeComponentCreation2((f20, g20) => {
            Row.create({ space: Space.S2 });
            Row.alignItems(VerticalAlign.Center);
            Row.layoutWeight(1);
            Row.padding({ bottom: Space.S4 });
        }, Row);
        this.observeComponentCreation2((d20, e20) => {
            Column.create({ space: Space.S1 });
            Column.alignItems(HorizontalAlign.Start);
            Column.layoutWeight(1);
        }, Column);
        this.observeComponentCreation2((b20, c20) => {
            Text.create(this.data.title);
            Text.fontSize(TypeScale.BODY_MD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
            Text.maxLines(1);
            Text.textOverflow({ overflow: TextOverflow.Ellipsis });
        }, Text);
        Text.pop();
        {
            this.observeComponentCreation2((x19, y19) => {
                if (y19) {
                    let z19 = new StatusBadge(this, { text: this.data.status, kind: 'submit' }, undefined, x19, () => { }, { page: "entry/src/main/ets/components/Rows.ets", line: 117, col: 11 });
                    ViewPU.create(z19);
                    let a20 = () => {
                        return {
                            text: this.data.status,
                            kind: 'submit'
                        };
                    };
                    z19.paramsGenerator_ = a20;
                }
                else {
                    this.updateStateVarsOfChildByElmtId(x19, {
                        text: this.data.status, kind: 'submit'
                    });
                }
            }, { name: "StatusBadge" });
        }
        Column.pop();
        this.observeComponentCreation2((t19, u19) => {
            If.create();
            if (this.data.status !== '未交') {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((v19, w19) => {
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
        Row.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(s19: Object): void {
    }
}
function dotColor(r19: string): string {
    if (r19 === '未交') {
        return correctionColor('二次订正');
    }
    if (r19 === '补交') {
        return correctionColor('待订正');
    }
    return correctionColor('已订正');
}
