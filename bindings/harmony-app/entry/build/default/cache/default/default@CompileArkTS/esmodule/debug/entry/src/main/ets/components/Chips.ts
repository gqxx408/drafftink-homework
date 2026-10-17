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
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__text = new SynchedPropertySimpleOneWayPU(params.text, this, "text");
        this.__color = new SynchedPropertySimpleOneWayPU(params.color, this, "color");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: Tag_Params) {
        if (params.text === undefined) {
            this.__text.set('');
        }
        if (params.color === undefined) {
            this.__color.set(Skeleton.TEXT_MUTED);
        }
    }
    updateStateVars(params: Tag_Params) {
        this.__text.reset(params.text);
        this.__color.reset(params.color);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__text.purgeDependencyOnElmtId(rmElmtId);
        this.__color.purgeDependencyOnElmtId(rmElmtId);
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
    set text(newValue: string) {
        this.__text.set(newValue);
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class StatusBadge extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__text = new SynchedPropertySimpleOneWayPU(params.text, this, "text");
        this.__kind = new SynchedPropertySimpleOneWayPU(params.kind, this, "kind");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: StatusBadge_Params) {
        if (params.text === undefined) {
            this.__text.set('');
        }
        if (params.kind === undefined) {
            this.__kind.set('submit');
        }
    }
    updateStateVars(params: StatusBadge_Params) {
        this.__text.reset(params.text);
        this.__kind.reset(params.kind);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__text.purgeDependencyOnElmtId(rmElmtId);
        this.__kind.purgeDependencyOnElmtId(rmElmtId);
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
    set text(newValue: string) {
        this.__text.set(newValue);
    }
    /** 'submit' 走提交状态色表；'correction' 走订正状态色表 */
    private __kind: SynchedPropertySimpleOneWayPU<string>;
    get kind() {
        return this.__kind.get();
    }
    set kind(newValue: string) {
        this.__kind.set(newValue);
    }
    private color(): string {
        return this.kind === 'correction'
            ? correctionColor(this.text)
            : submitColor(this.text);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class SeverityBadge extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__severity = new SynchedPropertySimpleOneWayPU(params.severity, this, "severity");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: SeverityBadge_Params) {
        if (params.severity === undefined) {
            this.__severity.set('');
        }
    }
    updateStateVars(params: SeverityBadge_Params) {
        this.__severity.reset(params.severity);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__severity.purgeDependencyOnElmtId(rmElmtId);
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
    set severity(newValue: string) {
        this.__severity.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create({ space: Space.S1 });
            Row.padding({ left: Space.S2, right: Space.S2, top: 3, bottom: 3 });
            Row.borderRadius(Radius.SM);
            Row.backgroundColor(levelColor(this.severity) + '22');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width(6);
            Row.height(6);
            Row.backgroundColor(levelColor(this.severity));
            Row.borderRadius(Radius.FULL);
        }, Row);
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class ProgressRow extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(params.label, this, "label");
        this.__done = new SynchedPropertySimpleOneWayPU(params.done, this, "done");
        this.__total = new SynchedPropertySimpleOneWayPU(params.total, this, "total");
        this.__color = new SynchedPropertySimpleOneWayPU(params.color, this, "color");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: ProgressRow_Params) {
        if (params.label === undefined) {
            this.__label.set('');
        }
        if (params.done === undefined) {
            this.__done.set(0);
        }
        if (params.total === undefined) {
            this.__total.set(0);
        }
        if (params.color === undefined) {
            this.__color.set(Level.OK);
        }
    }
    updateStateVars(params: ProgressRow_Params) {
        this.__label.reset(params.label);
        this.__done.reset(params.done);
        this.__total.reset(params.total);
        this.__color.reset(params.color);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__label.purgeDependencyOnElmtId(rmElmtId);
        this.__done.purgeDependencyOnElmtId(rmElmtId);
        this.__total.purgeDependencyOnElmtId(rmElmtId);
        this.__color.purgeDependencyOnElmtId(rmElmtId);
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
    set label(newValue: string) {
        this.__label.set(newValue);
    }
    private __done: SynchedPropertySimpleOneWayPU<number>;
    get done() {
        return this.__done.get();
    }
    set done(newValue: number) {
        this.__done.set(newValue);
    }
    private __total: SynchedPropertySimpleOneWayPU<number>;
    get total() {
        return this.__total.get();
    }
    set total(newValue: number) {
        this.__total.set(newValue);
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
            Row.create({ space: Space.S2 });
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 轨道 + 填充
            Row.create();
            // 轨道 + 填充
            Row.height(4);
            // 轨道 + 填充
            Row.layoutWeight(1);
            // 轨道 + 填充
            Row.backgroundColor(Skeleton.BORDER);
            // 轨道 + 填充
            Row.borderRadius(Radius.FULL);
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.height(4);
            Row.width(this.total > 0 ? `${this.done * 100 / this.total}%` : '0%');
            Row.backgroundColor(this.color);
            Row.borderRadius(Radius.FULL);
        }, Row);
        Row.pop();
        // 轨道 + 填充
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // 等宽数字，避免数字跳动
            Text.create(`${this.done}/${this.total}`);
            // 等宽数字，避免数字跳动
            Text.fontSize(TypeScale.LABEL_SM);
            // 等宽数字，避免数字跳动
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        // 等宽数字，避免数字跳动
        Text.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class FilterTab extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__label = new SynchedPropertySimpleOneWayPU(params.label, this, "label");
        this.__count = new SynchedPropertySimpleOneWayPU(params.count, this, "count");
        this.__active = new SynchedPropertySimpleOneWayPU(params.active, this, "active");
        this.onTap = undefined;
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: FilterTab_Params) {
        if (params.label === undefined) {
            this.__label.set('');
        }
        if (params.count === undefined) {
            this.__count.set(0);
        }
        if (params.active === undefined) {
            this.__active.set(false);
        }
        if (params.onTap !== undefined) {
            this.onTap = params.onTap;
        }
    }
    updateStateVars(params: FilterTab_Params) {
        this.__label.reset(params.label);
        this.__count.reset(params.count);
        this.__active.reset(params.active);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__label.purgeDependencyOnElmtId(rmElmtId);
        this.__count.purgeDependencyOnElmtId(rmElmtId);
        this.__active.purgeDependencyOnElmtId(rmElmtId);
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
    set label(newValue: string) {
        this.__label.set(newValue);
    }
    private __count: SynchedPropertySimpleOneWayPU<number>;
    get count() {
        return this.__count.get();
    }
    set count(newValue: number) {
        this.__count.set(newValue);
    }
    private __active: SynchedPropertySimpleOneWayPU<boolean>;
    get active() {
        return this.__active.get();
    }
    set active(newValue: boolean) {
        this.__active.set(newValue);
    }
    private onTap?: () => void;
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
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
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(this.label);
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(this.active ? '#ffffff' : Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            if (this.count > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
