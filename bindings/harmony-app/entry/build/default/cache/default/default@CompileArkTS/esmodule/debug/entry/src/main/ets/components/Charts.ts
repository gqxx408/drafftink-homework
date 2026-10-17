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
/** 提交率 → 柱色（≥90 绿 / ≥85 黄 / 其余红） */
function rateColor(rate: number): string {
    if (rate >= 90) {
        return Level.OK;
    }
    if (rate >= 85) {
        return Level.WARN;
    }
    return Level.URGENT;
}
/** 柱图区最大高度（vp），柱子按百分比缩放，避免超出容器 */
const CHART_MAX_H: number = 120;
const CHART_MIN_H: number = 12;
export class BarChart extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__data = new SynchedPropertyObjectOneWayPU(params.data, this, "data");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: BarChart_Params) {
        if (params.data === undefined) {
            this.__data.set([]);
        }
    }
    updateStateVars(params: BarChart_Params) {
        this.__data.reset(params.data);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__data.purgeDependencyOnElmtId(rmElmtId);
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
    set data(newValue: DayRate[]) {
        this.__data.set(newValue);
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width('100%');
            Row.justifyContent(FlexAlign.SpaceAround);
            Row.alignItems(VerticalAlign.Bottom);
            Row.padding({ top: Space.S3, bottom: Space.S3 });
            Row.backgroundColor(Skeleton.PANEL);
            Row.borderRadius(Radius.LG);
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            ForEach.create();
            const forEachItemGenFunction = _item => {
                const d = _item;
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create({ space: Space.S2 });
                    Column.alignItems(HorizontalAlign.Center);
                    Column.layoutWeight(1);
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    // 柱顶数值
                    Text.create(`${d.rate}%`);
                    // 柱顶数值
                    Text.fontSize(TypeScale.LABEL_SM);
                    // 柱顶数值
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                // 柱顶数值
                Text.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    // 柱体：高度 = 比例 * CHART_MAX_H
                    Row.create();
                    // 柱体：高度 = 比例 * CHART_MAX_H
                    Row.width(28);
                    // 柱体：高度 = 比例 * CHART_MAX_H
                    Row.height(Math.max(CHART_MIN_H, CHART_MAX_H * d.rate / 100));
                    // 柱体：高度 = 比例 * CHART_MAX_H
                    Row.backgroundColor(rateColor(d.rate));
                    // 柱体：高度 = 比例 * CHART_MAX_H
                    Row.borderRadius({ topLeft: Radius.SM, topRight: Radius.SM });
                }, Row);
                // 柱体：高度 = 比例 * CHART_MAX_H
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    // 星期标签
                    Text.create(d.day);
                    // 星期标签
                    Text.fontSize(TypeScale.LABEL_SM);
                    // 星期标签
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                // 星期标签
                Text.pop();
                Column.pop();
            };
            this.forEachUpdateFunction(elmtId, this.data, forEachItemGenFunction, (d: DayRate) => d.day, false, false);
        }, ForEach);
        ForEach.pop();
        Row.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class CorrectionBars extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__slices = new SynchedPropertyObjectOneWayPU(params.slices, this, "slices");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: CorrectionBars_Params) {
        if (params.slices === undefined) {
            this.__slices.set([]);
        }
    }
    updateStateVars(params: CorrectionBars_Params) {
        this.__slices.reset(params.slices);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__slices.purgeDependencyOnElmtId(rmElmtId);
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
    set slices(newValue: CorrectionSlice[]) {
        this.__slices.set(newValue);
    }
    /** 总量（切片 count 之和） */
    private total(): number {
        let t = 0;
        this.slices.forEach((s: CorrectionSlice) => { t += s.count; });
        return t;
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S3 });
            Column.width('100%');
            Column.padding({ top: Space.S3, bottom: Space.S3, left: Space.S4, right: Space.S4 });
            Column.backgroundColor(Skeleton.PANEL);
            Column.borderRadius(Radius.LG);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 分段条 ──
            Row.create();
            // ── 分段条 ──
            Row.width('100%');
            // ── 分段条 ──
            Row.borderRadius(Radius.FULL);
            // ── 分段条 ──
            Row.clip(true);
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            ForEach.create();
            const forEachItemGenFunction = _item => {
                const s = _item;
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    If.create();
                    if (this.total() > 0 && s.count > 0) {
                        this.ifElseBranchUpdateFunction(0, () => {
                            this.observeComponentCreation2((elmtId, isInitialRender) => {
                                Row.create();
                                Row.height(8);
                                Row.layoutWeight(s.count);
                                Row.backgroundColor(s.color);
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
            this.forEachUpdateFunction(elmtId, this.slices, forEachItemGenFunction, (s: CorrectionSlice) => s.label, false, false);
        }, ForEach);
        ForEach.pop();
        // ── 分段条 ──
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            // ── 图例：色点 + 标签 + 计数 ──
            Row.create();
            // ── 图例：色点 + 标签 + 计数 ──
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            ForEach.create();
            const forEachItemGenFunction = _item => {
                const s = _item;
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Row.create({ space: Space.S2 });
                    Row.layoutWeight(1);
                }, Row);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Row.create();
                    Row.width(8);
                    Row.height(8);
                    Row.backgroundColor(s.color);
                    Row.borderRadius(Radius.FULL);
                }, Row);
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(s.label);
                    Text.fontSize(TypeScale.BODY_SM);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(`${s.count}人`);
                    Text.fontSize(TypeScale.BODY_SM);
                    Text.fontWeight(Weight.MEDIUM);
                    Text.fontColor(Skeleton.TEXT_PRIMARY);
                }, Text);
                Text.pop();
                Row.pop();
            };
            this.forEachUpdateFunction(elmtId, this.slices, forEachItemGenFunction, (s: CorrectionSlice) => s.label, false, false);
        }, ForEach);
        ForEach.pop();
        // ── 图例：色点 + 标签 + 计数 ──
        Row.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
export class Dot extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__dotSize = new SynchedPropertySimpleOneWayPU(params.dotSize, this, "dotSize");
        this.__color = new SynchedPropertySimpleOneWayPU(params.color, this, "color");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: Dot_Params) {
        if (params.dotSize === undefined) {
            this.__dotSize.set(8);
        }
        if (params.color === undefined) {
            this.__color.set(Skeleton.TEXT_MUTED);
        }
    }
    updateStateVars(params: Dot_Params) {
        this.__dotSize.reset(params.dotSize);
        this.__color.reset(params.color);
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__dotSize.purgeDependencyOnElmtId(rmElmtId);
        this.__color.purgeDependencyOnElmtId(rmElmtId);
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
    set dotSize(newValue: number) {
        this.__dotSize.set(newValue);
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
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
}
