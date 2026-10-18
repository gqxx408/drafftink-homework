if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface FilterTab_Params {
    label?: string;
    count?: number;
    active?: boolean;
    onTap?: () => void;
}
interface ProgressRow_Params {
    label?: string;
    done?: number;
    total?: number;
    color?: string;
}
interface SeverityBadge_Params {
    severity?: string;
}
interface StatusBadge_Params {
    text?: string;
    kind?: string;
}
interface Tag_Params {
    text?: string;
    color?: string;
}
import { Skeleton, Space, Radius, TypeScale, Weight, Level, submitColor, correctionColor, levelColor, levelLabel } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
export class Tag extends ViewPU {
    constructor(w16, x16, y16, z16 = -1, a17 = undefined, b17) {
        super(w16, y16, z16, b17);
        if (typeof a17 === "function") {
            this.paramsGenerator_ = a17;
        }
        this.__text = new SynchedPropertySimpleOneWayPU(x16.text, this, "text");
        this.__color = new SynchedPropertySimpleOneWayPU(x16.color, this, "color");
        this.setInitiallyProvidedValue(x16);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(v16: Tag_Params) {
        if (v16.text === undefined) {
            this.__text.set('');
        }
        if (v16.color === undefined) {
            this.__color.set(Skeleton.TEXT_MUTED);
        }
    }
    updateStateVars(u16: Tag_Params) {
        this.__text.reset(u16.text);
        this.__color.reset(u16.color);
    }
    purgeVariableDependenciesOnElmtId(t16) {
        this.__text.purgeDependencyOnElmtId(t16);
        this.__color.purgeDependencyOnElmtId(t16);
    }
    aboutToBeDeleted() {
        this.__text.aboutToBeDeleted();
        this.__color.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __text: SynchedPropertySimpleOneWayPU<string>;
    get text() {
        return this.__text.get();
    }
    set text(s16: string) {
        this.__text.set(s16);
    }
    private __color: SynchedPropertySimpleOneWayPU<string>;
    get color() {
        return this.__color.get();
    }
    set color(r16: string) {
        this.__color.set(r16);
    }
    initialRender() {
        this.observeComponentCreation2((p16, q16) => {
            Text.create(this.text);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(this.color);
            Text.padding({ left: Space.S2, right: Space.S2, top: 2, bottom: 2 });
            Text.borderRadius(Radius.SM);
            Text.border({ width: 1, color: this.color });
        }, Text);
        Text.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(o16: Object): void {
    }
}
export class StatusBadge extends ViewPU {
    constructor(i16, j16, k16, l16 = -1, m16 = undefined, n16) {
        super(i16, k16, l16, n16);
        if (typeof m16 === "function") {
            this.paramsGenerator_ = m16;
        }
        this.__text = new SynchedPropertySimpleOneWayPU(j16.text, this, "text");
        this.__kind = new SynchedPropertySimpleOneWayPU(j16.kind, this, "kind");
        this.setInitiallyProvidedValue(j16);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(h16: StatusBadge_Params) {
        if (h16.text === undefined) {
            this.__text.set('');
        }
        if (h16.kind === undefined) {
            this.__kind.set('submit');
        }
    }
    updateStateVars(g16: StatusBadge_Params) {
        this.__text.reset(g16.text);
        this.__kind.reset(g16.kind);
    }
    purgeVariableDependenciesOnElmtId(f16) {
        this.__text.purgeDependencyOnElmtId(f16);
        this.__kind.purgeDependencyOnElmtId(f16);
    }
    aboutToBeDeleted() {
        this.__text.aboutToBeDeleted();
        this.__kind.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __text: SynchedPropertySimpleOneWayPU<string>;
    get text() {
        return this.__text.get();
    }
    set text(e16: string) {
        this.__text.set(e16);
    }
    private __kind: SynchedPropertySimpleOneWayPU<string>;
    get kind() {
        return this.__kind.get();
    }
    set kind(d16: string) {
        this.__kind.set(d16);
    }
    private color(): string {
        return this.kind === 'correction'
            ? correctionColor(this.text)
            : submitColor(this.text);
    }
    initialRender() {
        this.observeComponentCreation2((b16, c16) => {
            Text.create(this.text);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(this.color());
            Text.padding({ left: Space.S2, right: Space.S2, top: 2, bottom: 2 });
            Text.borderRadius(Radius.SM);
            Text.backgroundColor(this.color() + '22');
        }, Text);
        Text.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(a16: Object): void {
    }
}
export class SeverityBadge extends ViewPU {
    constructor(u15, v15, w15, x15 = -1, y15 = undefined, z15) {
        super(u15, w15, x15, z15);
        if (typeof y15 === "function") {
            this.paramsGenerator_ = y15;
        }
        this.__severity = new SynchedPropertySimpleOneWayPU(v15.severity, this, "severity");
        this.setInitiallyProvidedValue(v15);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(t15: SeverityBadge_Params) {
        if (t15.severity === undefined) {
            this.__severity.set('');
        }
    }
    updateStateVars(s15: SeverityBadge_Params) {
        this.__severity.reset(s15.severity);
    }
    purgeVariableDependenciesOnElmtId(r15) {
        this.__severity.purgeDependencyOnElmtId(r15);
    }
    aboutToBeDeleted() {
        this.__severity.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __severity: SynchedPropertySimpleOneWayPU<string>;
    get severity() {
        return this.__severity.get();
    }
    set severity(q15: string) {
        this.__severity.set(q15);
    }
    initialRender() {
        this.observeComponentCreation2((o15, p15) => {
            Row.create({ space: Space.S1 });
            Row.padding({ left: Space.S2, right: Space.S2, top: 3, bottom: 3 });
            Row.borderRadius(Radius.SM);
            Row.backgroundColor(levelColor(this.severity) + '22');
        }, Row);
        this.observeComponentCreation2((m15, n15) => {
            Row.create();
            Row.width(6);
            Row.height(6);
            Row.backgroundColor(levelColor(this.severity));
            Row.borderRadius(Radius.FULL);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((k15, l15) => {
            Text.create(levelLabel(this.severity));
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontWeight(Weight.MEDIUM);
            Text.fontColor(levelColor(this.severity));
        }, Text);
        Text.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(j15: Object): void {
    }
}
export class ProgressRow extends ViewPU {
    constructor(d15, e15, f15, g15 = -1, h15 = undefined, i15) {
        super(d15, f15, g15, i15);
        if (typeof h15 === "function") {
            this.paramsGenerator_ = h15;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(e15.label, this, "label");
        this.__done = new SynchedPropertySimpleOneWayPU(e15.done, this, "done");
        this.__total = new SynchedPropertySimpleOneWayPU(e15.total, this, "total");
        this.__color = new SynchedPropertySimpleOneWayPU(e15.color, this, "color");
        this.setInitiallyProvidedValue(e15);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(c15: ProgressRow_Params) {
        if (c15.label === undefined) {
            this.__label.set('');
        }
        if (c15.done === undefined) {
            this.__done.set(0);
        }
        if (c15.total === undefined) {
            this.__total.set(0);
        }
        if (c15.color === undefined) {
            this.__color.set(Level.OK);
        }
    }
    updateStateVars(b15: ProgressRow_Params) {
        this.__label.reset(b15.label);
        this.__done.reset(b15.done);
        this.__total.reset(b15.total);
        this.__color.reset(b15.color);
    }
    purgeVariableDependenciesOnElmtId(a15) {
        this.__label.purgeDependencyOnElmtId(a15);
        this.__done.purgeDependencyOnElmtId(a15);
        this.__total.purgeDependencyOnElmtId(a15);
        this.__color.purgeDependencyOnElmtId(a15);
    }
    aboutToBeDeleted() {
        this.__label.aboutToBeDeleted();
        this.__done.aboutToBeDeleted();
        this.__total.aboutToBeDeleted();
        this.__color.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __label: SynchedPropertySimpleOneWayPU<string>;
    get label() {
        return this.__label.get();
    }
    set label(z14: string) {
        this.__label.set(z14);
    }
    private __done: SynchedPropertySimpleOneWayPU<number>;
    get done() {
        return this.__done.get();
    }
    set done(y14: number) {
        this.__done.set(y14);
    }
    private __total: SynchedPropertySimpleOneWayPU<number>;
    get total() {
        return this.__total.get();
    }
    set total(x14: number) {
        this.__total.set(x14);
    }
    private __color: SynchedPropertySimpleOneWayPU<string>;
    get color() {
        return this.__color.get();
    }
    set color(w14: string) {
        this.__color.set(w14);
    }
    initialRender() {
        this.observeComponentCreation2((u14, v14) => {
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((s14, t14) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((q14, r14) => {
            Row.create();
            Row.height(4);
            Row.layoutWeight(1);
            Row.backgroundColor(Skeleton.BORDER);
            Row.borderRadius(Radius.FULL);
        }, Row);
        this.observeComponentCreation2((o14, p14) => {
            Row.create();
            Row.height(4);
            Row.width(this.total > 0 ? `${this.done * 100 / this.total}%` : '0%');
            Row.backgroundColor(this.color);
            Row.borderRadius(Radius.FULL);
        }, Row);
        Row.pop();
        Row.pop();
        this.observeComponentCreation2((m14, n14) => {
            Text.create(`${this.done}/${this.total}`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(l14: Object): void {
    }
}
export class FilterTab extends ViewPU {
    constructor(f14, g14, h14, i14 = -1, j14 = undefined, k14) {
        super(f14, h14, i14, k14);
        if (typeof j14 === "function") {
            this.paramsGenerator_ = j14;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(g14.label, this, "label");
        this.__count = new SynchedPropertySimpleOneWayPU(g14.count, this, "count");
        this.__active = new SynchedPropertySimpleOneWayPU(g14.active, this, "active");
        this.onTap = undefined;
        this.setInitiallyProvidedValue(g14);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(e14: FilterTab_Params) {
        if (e14.label === undefined) {
            this.__label.set('');
        }
        if (e14.count === undefined) {
            this.__count.set(0);
        }
        if (e14.active === undefined) {
            this.__active.set(false);
        }
        if (e14.onTap !== undefined) {
            this.onTap = e14.onTap;
        }
    }
    updateStateVars(d14: FilterTab_Params) {
        this.__label.reset(d14.label);
        this.__count.reset(d14.count);
        this.__active.reset(d14.active);
    }
    purgeVariableDependenciesOnElmtId(c14) {
        this.__label.purgeDependencyOnElmtId(c14);
        this.__count.purgeDependencyOnElmtId(c14);
        this.__active.purgeDependencyOnElmtId(c14);
    }
    aboutToBeDeleted() {
        this.__label.aboutToBeDeleted();
        this.__count.aboutToBeDeleted();
        this.__active.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __label: SynchedPropertySimpleOneWayPU<string>;
    get label() {
        return this.__label.get();
    }
    set label(b14: string) {
        this.__label.set(b14);
    }
    private __count: SynchedPropertySimpleOneWayPU<number>;
    get count() {
        return this.__count.get();
    }
    set count(a14: number) {
        this.__count.set(a14);
    }
    private __active: SynchedPropertySimpleOneWayPU<boolean>;
    get active() {
        return this.__active.get();
    }
    set active(z13: boolean) {
        this.__active.set(z13);
    }
    private onTap?: () => void;
    initialRender() {
        this.observeComponentCreation2((x13, y13) => {
            Row.create({ space: Space.S1 });
            Row.padding({ left: Space.S3, right: Space.S3, top: Space.S2, bottom: Space.S2 });
            Row.borderRadius(Radius.FULL);
            Row.backgroundColor(this.active ? Skeleton.ACCENT : Skeleton.PANEL_2);
            Row.onClick(() => {
                if (this.onTap) {
                    this.onTap();
                }
            });
        }, Row);
        this.observeComponentCreation2((v13, w13) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(this.active ? '#ffffff' : Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((r13, s13) => {
            If.create();
            if (this.count > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((t13, u13) => {
                        Text.create(`${this.count}`);
                        Text.fontSize(TypeScale.LABEL_SM);
                        Text.fontColor(this.active ? '#ffffff' : Skeleton.TEXT_MUTED);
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
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(q13: Object): void {
    }
}
