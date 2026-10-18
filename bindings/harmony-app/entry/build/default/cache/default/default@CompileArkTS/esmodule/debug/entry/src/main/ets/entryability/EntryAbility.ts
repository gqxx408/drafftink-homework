import UIAbility from "@ohos:app.ability.UIAbility";
import type window from "@ohos:window";
import { HomeworkCore } from "@app:com.drafftink.homework/entry/homework_harmony_napi";
import { setRepo } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { FfiRepo } from "@bundle:com.drafftink.homework/entry/ets/common/FfiRepo";
import { setCore } from "@bundle:com.drafftink.homework/entry/ets/common/Bootstrap";
export default class EntryAbility extends UIAbility {
    private core: HomeworkCore | null = null;
    onWindowStageCreate(windowStage: window.WindowStage): void {
        this.bootstrapCore();
        // 首启路由（Setup 还是 Dashboard）由 Index 自己判断，这里只负责加载根页。
        // ⚠️ bootstrapCore 必须在 loadContent **之前**，否则首帧拿到 Mock 数据。
        try {
            windowStage.loadContent('pages/Index');
        }
        catch (e) {
            // ArkTS 严格模式：可能抛异常的函数要显式处理，否则编译期 WARN
            console.error(`[homework] loadContent 失败：${e}`);
        }
    }
    onWindowStageDestroy(): void {
        // Core 必须在页面销毁时停任务、清订阅表（提示词 §4：不解绑则 tsfn 持有的
        // ArkTS 回调对象让 Core 永远活不过页面，GC 收不掉）。
        this.core?.dispose();
        this.core = null;
    }
    /**
     * 建 Core + 切数据源。**必须在 loadContent 之前**跑完，
     * 否则首帧会拿到 Mock 数据（闪一下假数据）。
     */
    private bootstrapCore(): void {
        try {
            // 业务时区固定东八区：判定层的窗口切分按它算，**不是**设备时区
            const dbPath = `${this.context.filesDir}/hw.db`;
            const core = HomeworkCore.create({
                dbPath: dbPath,
                businessTz: 'UTC+8',
                dropThreshold: 10,
                dropConsecutive: 1,
                missingCount: 2,
                windowDays: 14,
                pageSize: 50
            });
            core.start();
            this.core = core;
            setCore(core);
            setRepo(new FfiRepo(core));
        }
        catch (e) {
            // §6：初始化失败**不静默**。保留 MockRepo 让 UI 仍可渲染，但必须留痕。
            // 真机上应接 hilog；这里先 console.error 兜底。
            console.error(`[homework-core] Core 初始化失败，回落 MockRepo: ${e}`);
        }
    }
}
