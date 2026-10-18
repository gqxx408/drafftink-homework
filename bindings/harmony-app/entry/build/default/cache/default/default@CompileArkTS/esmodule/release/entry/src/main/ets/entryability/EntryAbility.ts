import UIAbility from "@ohos:app.ability.UIAbility";
import type window from "@ohos:window";
import { HomeworkCore } from "@app:com.drafftink.homework/entry/homework_harmony_napi";
import { setRepo } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { FfiRepo } from "@bundle:com.drafftink.homework/entry/ets/common/FfiRepo";
import { setCore } from "@bundle:com.drafftink.homework/entry/ets/common/Bootstrap";
export default class EntryAbility extends UIAbility {
    private core: HomeworkCore | null = null;
    onWindowStageCreate(b26: window.WindowStage): void {
        this.bootstrapCore();
        try {
            b26.loadContent('pages/Index');
        }
        catch (c26) {
            console.error(`[homework] loadContent 失败：${c26}`);
        }
    }
    onWindowStageDestroy(): void {
        this.core?.dispose();
        this.core = null;
    }
    private bootstrapCore(): void {
        try {
            const z25 = `${this.context.filesDir}/hw.db`;
            const a26 = HomeworkCore.create({
                dbPath: z25,
                businessTz: 'UTC+8',
                dropThreshold: 10,
                dropConsecutive: 1,
                missingCount: 2,
                windowDays: 14,
                pageSize: 50
            });
            a26.start();
            this.core = a26;
            setCore(a26);
            setRepo(new FfiRepo(a26));
        }
        catch (y25) {
            console.error(`[homework-core] Core 初始化失败，回落 MockRepo: ${y25}`);
        }
    }
}
