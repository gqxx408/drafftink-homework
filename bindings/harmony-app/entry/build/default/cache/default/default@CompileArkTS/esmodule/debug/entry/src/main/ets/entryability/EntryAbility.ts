import UIAbility from "@ohos:app.ability.UIAbility";
import type window from "@ohos:window";
import { HomeworkCore } from "@app:com.drafftink.homework/entry/homework_harmony_napi";
import { setRepo } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { FfiRepo } from "@bundle:com.drafftink.homework/entry/ets/common/FfiRepo";
import { setCore } from "@bundle:com.drafftink.homework/entry/ets/common/Bootstrap";
import { setClassId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
export default class EntryAbility extends UIAbility {
    private core: HomeworkCore | null = null;
    onWindowStageCreate(windowStage: window.WindowStage): void {
        this.bootstrapCore();
        // 首启路由：库里没有班级 → 先建班导学生；否则直接进首页。
        // ⚠️ bootstrapCore 必须在 loadContent **之前**，否则首帧拿到 Mock 数据。
        const firstPage: string = this.hasAnyClass() ? 'pages/Dashboard' : 'pages/Setup';
        windowStage.loadContent(firstPage);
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
    /**
     * 库里是否已有班级（决定首启走 Setup 还是 Dashboard）。
     *
     * ⚠️ 目前假设「第一个班就是 id=1」：`hasAnyClass()` 只回答有/没有，
     * 不返回 id。首启只会建一个班，够用；将来要多班，应让 Rust 侧加
     * `get_classes()` 返回列表，而不是把这里猜得更复杂。
     */
    private hasAnyClass(): boolean {
        if (this.core === null) {
            return false;
        }
        try {
            if (this.core.hasAnyClass()) {
                setClassId(1);
                return true;
            }
        }
        catch (e) {
            console.error(`[homework-core] 探测班级失败：${e}`);
        }
        return false;
    }
}
