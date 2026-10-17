if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface Setup_Params {
    className?: string;
    roster?: string;
    error?: string;
    busy?: boolean;
}
import router from "@ohos:router";
import { Skeleton, Space, Radius, TypeScale, Weight } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { createClass, importStudents } from "@bundle:com.drafftink.homework/entry/ets/common/Bootstrap";
class Setup extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__className = new ObservedPropertySimplePU('', this, "className");
        this.__roster = new ObservedPropertySimplePU('', this, "roster");
        this.__error = new ObservedPropertySimplePU('', this, "error");
        this.__busy = new ObservedPropertySimplePU(false, this, "busy");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: Setup_Params) {
        if (params.className !== undefined) {
            this.className = params.className;
        }
        if (params.roster !== undefined) {
            this.roster = params.roster;
        }
        if (params.error !== undefined) {
            this.error = params.error;
        }
        if (params.busy !== undefined) {
            this.busy = params.busy;
        }
    }
    updateStateVars(params: Setup_Params) {
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__className.purgeDependencyOnElmtId(rmElmtId);
        this.__roster.purgeDependencyOnElmtId(rmElmtId);
        this.__error.purgeDependencyOnElmtId(rmElmtId);
        this.__busy.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__className.aboutToBeDeleted();
        this.__roster.aboutToBeDeleted();
        this.__error.aboutToBeDeleted();
        this.__busy.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __className: ObservedPropertySimplePU<string>;
    get className() {
        return this.__className.get();
    }
    set className(newValue: string) {
        this.__className.set(newValue);
    }
    private __roster: ObservedPropertySimplePU<string>;
    get roster() {
        return this.__roster.get();
    }
    set roster(newValue: string) {
        this.__roster.set(newValue);
    }
    private __error: ObservedPropertySimplePU<string>;
    get error() {
        return this.__error.get();
    }
    set error(newValue: string) {
        this.__error.set(newValue);
    }
    private __busy: ObservedPropertySimplePU<boolean>;
    get busy() {
        return this.__busy.get();
    }
    set busy(newValue: boolean) {
        this.__busy.set(newValue);
    }
    /** 名单解析预览（边打边看到导几个人） */
    private previewCount(): number {
        const lines: string[] = this.roster
            .split('\n')
            .filter((l: string) => {
            const t: string = l.trim();
            return t.length > 0 && !t.startsWith('#');
        });
        return lines.length;
    }
    private submit(): void {
        this.error = '';
        const name: string = this.className.trim();
        if (name.length === 0) {
            this.error = '请先填班级名称';
            return;
        }
        if (this.previewCount() === 0) {
            this.error = '请先填学生名单（每行一位：学号 姓名）';
            return;
        }
        this.busy = true;
        try {
            // 1) 建班（driver 自己定 teacher 归属，§6）
            const classId: number = createClass(name);
            // 2) 导学生。学号重复会抛 Conflict——原样透出，不吞
            const n: number = importStudents(classId, this.roster);
            if (n === 0) {
                this.error = '没有解析出有效行；每行格式应为「学号 姓名」';
                this.busy = false;
                return;
            }
            // 3) 进首页
            router.replaceUrl({ url: 'pages/Dashboard' });
        }
        catch (e) {
            // §6：错误信息不含敏感细节；这里原样显示 driver 给的 message
            this.error = `导入失败：${e}`;
            this.busy = false;
        }
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Column.create({ space: Space.S6 });
            Column.width('100%');
            Column.height('100%');
            Column.padding({ left: Space.S5, right: Space.S5, top: Space.S8 });
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 标题区 ── */
            Column.create({ space: Space.S2 });
            /* ── 标题区 ── */
            Column.alignItems(HorizontalAlign.Start);
            /* ── 标题区 ── */
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('欢迎使用作业统计');
            Text.fontSize(TypeScale.DISPLAY_MD);
            Text.fontWeight(Weight.BOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('先把班级和学生名单建好，之后就能看真实数据了');
            Text.fontSize(TypeScale.BODY_MD);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        /* ── 标题区 ── */
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 班级名称 ── */
            Column.create({ space: Space.S2 });
            /* ── 班级名称 ── */
            Column.alignItems(HorizontalAlign.Start);
            /* ── 班级名称 ── */
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('班级名称');
            Text.fontSize(TypeScale.LABEL_LG);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            TextInput.create({ placeholder: '例如：初三（2）班', text: this.className });
            TextInput.onChange((v: string) => {
                this.className = v;
            });
            TextInput.backgroundColor(Skeleton.PANEL);
            TextInput.borderRadius(Radius.MD);
            TextInput.padding(Space.S3);
        }, TextInput);
        /* ── 班级名称 ── */
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 学生名单 ── */
            Column.create({ space: Space.S2 });
            /* ── 学生名单 ── */
            Column.alignItems(HorizontalAlign.Start);
            /* ── 学生名单 ── */
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Row.create();
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('学生名单');
            Text.fontSize(TypeScale.LABEL_LG);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Blank.create();
            Blank.layoutWeight(1);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create(`已识别 ${this.previewCount()} 人`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.ACCENT);
        }, Text);
        Text.pop();
        Row.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            TextArea.create({ placeholder: '每行一位学生：学号 姓名\n例如：\n20260101 张明轩\n20260102 李思琪' });
            TextArea.onChange((v: string) => {
                this.roster = v;
            });
            TextArea.height(220);
            TextArea.backgroundColor(Skeleton.PANEL);
            TextArea.borderRadius(Radius.MD);
            TextArea.padding(Space.S3);
        }, TextArea);
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            Text.create('支持空格 / 逗号分隔；# 开头的行会被忽略');
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        /* ── 学生名单 ── */
        Column.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            If.create();
            /* ── 错误提示 ── */
            if (this.error.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        Text.create(this.error);
                        Text.fontSize(TypeScale.BODY_SM);
                        Text.fontColor('#ff5c5c');
                        Text.width('100%');
                    }, Text);
                    Text.pop();
                });
            }
            /* ── 提交 ── */
            else {
                this.ifElseBranchUpdateFunction(1, () => {
                });
            }
        }, If);
        If.pop();
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            /* ── 提交 ── */
            Button.createWithLabel(this.busy ? '正在导入…' : '开始使用');
            /* ── 提交 ── */
            Button.fontSize(TypeScale.TITLE_MD);
            /* ── 提交 ── */
            Button.fontWeight(Weight.SEMIBOLD);
            /* ── 提交 ── */
            Button.backgroundColor(this.busy ? Skeleton.PANEL_2 : Skeleton.ACCENT);
            /* ── 提交 ── */
            Button.fontColor('#ffffff');
            /* ── 提交 ── */
            Button.borderRadius(Radius.MD);
            /* ── 提交 ── */
            Button.padding({ top: Space.S3, bottom: Space.S3 });
            /* ── 提交 ── */
            Button.width('100%');
            /* ── 提交 ── */
            Button.enabled(!this.busy);
            /* ── 提交 ── */
            Button.onClick(() => this.submit());
        }, Button);
        /* ── 提交 ── */
        Button.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
    }
    static getEntryName(): string {
        return "Setup";
    }
}
registerNamedRoute(() => new Setup(undefined, {}), "", { bundleName: "com.drafftink.homework", moduleName: "entry", pagePath: "pages/Setup", pageFullPath: "entry/src/main/ets/pages/Setup", integratedHsp: "false", moduleType: "followWithHap" });
