if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface Dot_Params {
    dotSize?: number;
    color?: string;
}
interface CorrectionBars_Params {
    slices?: CorrectionSlice[];
}
interface BarChart_Params {
    data?: DayRate[];
}
import { Skeleton, Space, Radius, TypeScale, Weight, Level } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { DayRate, CorrectionSlice } from '../common/Models';
function rateColor(p13: number): string {
    if (p13 >= 90) {
        return Level.OK;
    }
    if (p13 >= 85) {
        return Level.WARN;
    }
    return Level.URGENT;
}
const CHART_MAX_H: number = 120;
const CHART_MIN_H: number = 12;
export class BarChart extends ViewPU {
    constructor(j13, k13, l13, m13 = -1, n13 = undefined, o13) {
        super(j13, l13, m13, o13);
        if (typeof n13 === "function") {
            this.paramsGenerator_ = n13;
        }
        this.__data = new SynchedPropertyObjectOneWayPU(k13.data, this, "data");
        this.setInitiallyProvidedValue(k13);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(i13: BarChart_Params) {
        if (i13.data === undefined) {
            this.__data.set([]);
        }
    }
    updateStateVars(h13: BarChart_Params) {
        this.__data.reset(h13.data);
    }
    purgeVariableDependenciesOnElmtId(g13) {
        this.__data.purgeDependencyOnElmtId(g13);
    }
    aboutToBeDeleted() {
        this.__data.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __data: SynchedPropertySimpleOneWayPU<DayRate[]>;
    get data() {
        return this.__data.get();
    }
    set data(f13: DayRate[]) {
        this.__data.set(f13);
    }
    initialRender() {
        this.observeComponentCreation2((d13, e13) => {
            Row.create();
            Row.width('100%');
            Row.justifyContent(FlexAlign.SpaceAround);
            Row.alignItems(VerticalAlign.Bottom);
            Row.padding({ top: Space.S3, bottom: Space.S3 });
            Row.backgroundColor(Skeleton.PANEL);
            Row.borderRadius(Radius.LG);
        }, Row);
        this.observeComponentCreation2((p12, q12) => {
            ForEach.create();
            const r12 = t12 => {
                const u12 = t12;
                this.observeComponentCreation2((b13, c13) => {
                    Column.create({ space: Space.S2 });
                    Column.alignItems(HorizontalAlign.Center);
                    Column.layoutWeight(1);
                }, Column);
                this.observeComponentCreation2((z12, a13) => {
                    Text.create(`${u12.rate}%`);
                    Text.fontSize(TypeScale.LABEL_SM);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((x12, y12) => {
                    Row.create();
                    Row.width(28);
                    Row.height(Math.max(CHART_MIN_H, CHART_MAX_H * u12.rate / 100));
                    Row.backgroundColor(rateColor(u12.rate));
                    Row.borderRadius({ topLeft: Radius.SM, topRight: Radius.SM });
                }, Row);
                Row.pop();
                this.observeComponentCreation2((v12, w12) => {
                    Text.create(u12.day);
                    Text.fontSize(TypeScale.LABEL_SM);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                Column.pop();
            };
            this.forEachUpdateFunction(p12, this.data, r12, (s12: DayRate) => s12.day, false, false);
        }, ForEach);
        ForEach.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(o12: Object): void {
    }
}
export class CorrectionBars extends ViewPU {
    constructor(i12, j12, k12, l12 = -1, m12 = undefined, n12) {
        super(i12, k12, l12, n12);
        if (typeof m12 === "function") {
            this.paramsGenerator_ = m12;
        }
        this.__slices = new SynchedPropertyObjectOneWayPU(j12.slices, this, "slices");
        this.setInitiallyProvidedValue(j12);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(h12: CorrectionBars_Params) {
        if (h12.slices === undefined) {
            this.__slices.set([]);
        }
    }
    updateStateVars(g12: CorrectionBars_Params) {
        this.__slices.reset(g12.slices);
    }
    purgeVariableDependenciesOnElmtId(f12) {
        this.__slices.purgeDependencyOnElmtId(f12);
    }
    aboutToBeDeleted() {
        this.__slices.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __slices: SynchedPropertySimpleOneWayPU<CorrectionSlice[]>;
    get slices() {
        return this.__slices.get();
    }
    set slices(e12: CorrectionSlice[]) {
        this.__slices.set(e12);
    }
    private total(): number {
        let c12 = 0;
        this.slices.forEach((d12: CorrectionSlice) => { c12 += d12.count; });
        return c12;
    }
    initialRender() {
        this.observeComponentCreation2((a12, b12) => {
            Column.create({ space: Space.S3 });
            Column.width('100%');
            Column.padding({ top: Space.S3, bottom: Space.S3, left: Space.S4, right: Space.S4 });
            Column.backgroundColor(Skeleton.PANEL);
            Column.borderRadius(Radius.LG);
        }, Column);
        this.observeComponentCreation2((y11, z11) => {
            Row.create();
            Row.width('100%');
            Row.borderRadius(Radius.FULL);
            Row.clip(true);
        }, Row);
        this.observeComponentCreation2((o11, p11) => {
            ForEach.create();
            const q11 = s11 => {
                const t11 = s11;
                this.observeComponentCreation2((u11, v11) => {
                    If.create();
                    if (this.total() > 0 && t11.count > 0) {
                        this.ifElseBranchUpdateFunction(0, () => {
                            this.observeComponentCreation2((w11, x11) => {
                                Row.create();
                                Row.height(8);
                                Row.layoutWeight(t11.count);
                                Row.backgroundColor(t11.color);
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
            };
            this.forEachUpdateFunction(o11, this.slices, q11, (r11: CorrectionSlice) => r11.label, false, false);
        }, ForEach);
        ForEach.pop();
        Row.pop();
        this.observeComponentCreation2((m11, n11) => {
            Row.create();
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((y10, z10) => {
            ForEach.create();
            const a11 = c11 => {
                const d11 = c11;
                this.observeComponentCreation2((k11, l11) => {
                    Row.create({ space: Space.S2 });
                    Row.layoutWeight(1);
                }, Row);
                this.observeComponentCreation2((i11, j11) => {
                    Row.create();
                    Row.width(8);
                    Row.height(8);
                    Row.backgroundColor(d11.color);
                    Row.borderRadius(Radius.FULL);
                }, Row);
                Row.pop();
                this.observeComponentCreation2((g11, h11) => {
                    Text.create(d11.label);
                    Text.fontSize(TypeScale.BODY_SM);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((e11, f11) => {
                    Text.create(`${d11.count}人`);
                    Text.fontSize(TypeScale.BODY_SM);
                    Text.fontWeight(Weight.MEDIUM);
                    Text.fontColor(Skeleton.TEXT_PRIMARY);
                }, Text);
                Text.pop();
                Row.pop();
            };
            this.forEachUpdateFunction(y10, this.slices, a11, (b11: CorrectionSlice) => b11.label, false, false);
        }, ForEach);
        ForEach.pop();
        Row.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(x10: Object): void {
    }
}
export class Dot extends ViewPU {
    constructor(r10, s10, t10, u10 = -1, v10 = undefined, w10) {
        super(r10, t10, u10, w10);
        if (typeof v10 === "function") {
            this.paramsGenerator_ = v10;
        }
        this.__dotSize = new SynchedPropertySimpleOneWayPU(s10.dotSize, this, "dotSize");
        this.__color = new SynchedPropertySimpleOneWayPU(s10.color, this, "color");
        this.setInitiallyProvidedValue(s10);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(q10: Dot_Params) {
        if (q10.dotSize === undefined) {
            this.__dotSize.set(8);
        }
        if (q10.color === undefined) {
            this.__color.set(Skeleton.TEXT_MUTED);
        }
    }
    updateStateVars(p10: Dot_Params) {
        this.__dotSize.reset(p10.dotSize);
        this.__color.reset(p10.color);
    }
    purgeVariableDependenciesOnElmtId(o10) {
        this.__dotSize.purgeDependencyOnElmtId(o10);
        this.__color.purgeDependencyOnElmtId(o10);
    }
    aboutToBeDeleted() {
        this.__dotSize.aboutToBeDeleted();
        this.__color.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __dotSize: SynchedPropertySimpleOneWayPU<number>;
    get dotSize() {
        return this.__dotSize.get();
    }
    set dotSize(n10: number) {
        this.__dotSize.set(n10);
    }
    private __color: SynchedPropertySimpleOneWayPU<string>;
    get color() {
        return this.__color.get();
    }
    set color(m10: string) {
        this.__color.set(m10);
    }
    initialRender() {
        this.observeComponentCreation2((k10, l10) => {
            Row.create();
            Row.width(this.dotSize);
            Row.height(this.dotSize);
            Row.backgroundColor(this.color);
            Row.borderRadius(Radius.FULL);
        }, Row);
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(j10: Object): void {
    }
}
