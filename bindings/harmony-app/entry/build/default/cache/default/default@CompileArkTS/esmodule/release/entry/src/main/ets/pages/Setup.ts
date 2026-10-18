if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface SetupPage_Params {
    onDone?: () => void;
    className?: string;
    roster?: string;
    error?: string;
    busy?: boolean;
}
import { Skeleton, Space, Radius, TypeScale, Weight } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import { createClass, importStudents } from "@bundle:com.drafftink.homework/entry/ets/common/Bootstrap";
export class SetupPage extends ViewPU {
    constructor(e43, f43, g43, h43 = -1, i43 = undefined, j43) {
        super(e43, g43, h43, j43);
        if (typeof i43 === "function") {
            this.paramsGenerator_ = i43;
        }
        this.onDone = undefined;
        this.__className = new ObservedPropertySimplePU('', this, "className");
        this.__roster = new ObservedPropertySimplePU('', this, "roster");
        this.__error = new ObservedPropertySimplePU('', this, "error");
        this.__busy = new ObservedPropertySimplePU(false, this, "busy");
        this.setInitiallyProvidedValue(f43);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(d43: SetupPage_Params) {
        if (d43.onDone !== undefined) {
            this.onDone = d43.onDone;
        }
        if (d43.className !== undefined) {
            this.className = d43.className;
        }
        if (d43.roster !== undefined) {
            this.roster = d43.roster;
        }
        if (d43.error !== undefined) {
            this.error = d43.error;
        }
        if (d43.busy !== undefined) {
            this.busy = d43.busy;
        }
    }
    updateStateVars(c43: SetupPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(b43) {
        this.__className.purgeDependencyOnElmtId(b43);
        this.__roster.purgeDependencyOnElmtId(b43);
        this.__error.purgeDependencyOnElmtId(b43);
        this.__busy.purgeDependencyOnElmtId(b43);
    }
    aboutToBeDeleted() {
        this.__className.aboutToBeDeleted();
        this.__roster.aboutToBeDeleted();
        this.__error.aboutToBeDeleted();
        this.__busy.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private onDone?: () => void;
    private __className: ObservedPropertySimplePU<string>;
    get className() {
        return this.__className.get();
    }
    set className(a43: string) {
        this.__className.set(a43);
    }
    private __roster: ObservedPropertySimplePU<string>;
    get roster() {
        return this.__roster.get();
    }
    set roster(z42: string) {
        this.__roster.set(z42);
    }
    private __error: ObservedPropertySimplePU<string>;
    get error() {
        return this.__error.get();
    }
    set error(y42: string) {
        this.__error.set(y42);
    }
    private __busy: ObservedPropertySimplePU<boolean>;
    get busy() {
        return this.__busy.get();
    }
    set busy(x42: boolean) {
        this.__busy.set(x42);
    }
    private previewCount(): number {
        const u42: string[] = this.roster
            .split('\n')
            .filter((v42: string) => {
            const w42: string = v42.trim();
            return w42.length > 0 && !w42.startsWith('#');
        });
        return u42.length;
    }
    private submit(): void {
        this.error = '';
        const q42: string = this.className.trim();
        if (q42.length === 0) {
            this.error = '请先填班级名称';
            return;
        }
        if (this.previewCount() === 0) {
            this.error = '请先填学生名单（每行一位：学号 姓名）';
            return;
        }
        this.busy = true;
        try {
            const s42: number = createClass(q42);
            const t42: number = importStudents(s42, this.roster);
            if (t42 === 0) {
                this.error = '没有解析出有效行；每行格式应为「学号 姓名」';
                this.busy = false;
                return;
            }
            if (this.onDone) {
                this.onDone();
            }
        }
        catch (r42) {
            this.error = `导入失败：${r42}`;
            this.busy = false;
        }
    }
    initialRender() {
        this.observeComponentCreation2((o42, p42) => {
            Column.create({ space: Space.S6 });
            Column.width('100%');
            Column.height('100%');
            Column.padding({ left: Space.S5, right: Space.S5, top: Space.S8 });
            Column.backgroundColor(Skeleton.BG);
        }, Column);
        this.observeComponentCreation2((m42, n42) => {
            Column.create({ space: Space.S2 });
            Column.alignItems(HorizontalAlign.Start);
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((k42, l42) => {
            Text.create('欢迎使用作业统计');
            Text.fontSize(TypeScale.DISPLAY_MD);
            Text.fontWeight(Weight.BOLD);
            Text.fontColor(Skeleton.TEXT_PRIMARY);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((i42, j42) => {
            Text.create('先把班级和学生名单建好，之后就能看真实数据了');
            Text.fontSize(TypeScale.BODY_MD);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Column.pop();
        this.observeComponentCreation2((g42, h42) => {
            Column.create({ space: Space.S2 });
            Column.alignItems(HorizontalAlign.Start);
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((e42, f42) => {
            Text.create('班级名称');
            Text.fontSize(TypeScale.LABEL_LG);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((b42, c42) => {
            TextInput.create({ placeholder: '例如：初三（2）班', text: this.className });
            TextInput.onChange((d42: string) => {
                this.className = d42;
            });
            TextInput.backgroundColor(Skeleton.PANEL);
            TextInput.borderRadius(Radius.MD);
            TextInput.padding(Space.S3);
        }, TextInput);
        Column.pop();
        this.observeComponentCreation2((z41, a42) => {
            Column.create({ space: Space.S2 });
            Column.alignItems(HorizontalAlign.Start);
            Column.width('100%');
        }, Column);
        this.observeComponentCreation2((x41, y41) => {
            Row.create();
            Row.width('100%');
        }, Row);
        this.observeComponentCreation2((v41, w41) => {
            Text.create('学生名单');
            Text.fontSize(TypeScale.LABEL_LG);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        this.observeComponentCreation2((t41, u41) => {
            Blank.create();
            Blank.layoutWeight(1);
        }, Blank);
        Blank.pop();
        this.observeComponentCreation2((r41, s41) => {
            Text.create(`已识别 ${this.previewCount()} 人`);
            Text.fontSize(TypeScale.LABEL_SM);
            Text.fontColor(Skeleton.ACCENT);
        }, Text);
        Text.pop();
        Row.pop();
        this.observeComponentCreation2((o41, p41) => {
            TextArea.create({ placeholder: '每行一位学生：学号 姓名\n例如：\n20260101 张明轩\n20260102 李思琪' });
            TextArea.onChange((q41: string) => {
                this.roster = q41;
            });
            TextArea.height(220);
            TextArea.backgroundColor(Skeleton.PANEL);
            TextArea.borderRadius(Radius.MD);
            TextArea.padding(Space.S3);
        }, TextArea);
        this.observeComponentCreation2((m41, n41) => {
            Text.create('支持空格 / 逗号分隔；# 开头的行会被忽略');
            Text.fontSize(TypeScale.BODY_SM);
            Text.fontColor(Skeleton.TEXT_MUTED);
        }, Text);
        Text.pop();
        Column.pop();
        this.observeComponentCreation2((i41, j41) => {
            If.create();
            if (this.error.length > 0) {
                this.ifElseBranchUpdateFunction(0, () => {
                    this.observeComponentCreation2((k41, l41) => {
                        Text.create(this.error);
                        Text.fontSize(TypeScale.BODY_SM);
                        Text.fontColor('#ff5c5c');
                        Text.width('100%');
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
        this.observeComponentCreation2((g41, h41) => {
            Button.createWithLabel(this.busy ? '正在导入…' : '开始使用');
            Button.fontSize(TypeScale.TITLE_MD);
            Button.fontWeight(Weight.SEMIBOLD);
            Button.backgroundColor(this.busy ? Skeleton.PANEL_2 : Skeleton.ACCENT);
            Button.fontColor('#ffffff');
            Button.borderRadius(Radius.MD);
            Button.padding({ top: Space.S3, bottom: Space.S3 });
            Button.width('100%');
            Button.enabled(!this.busy);
            Button.onClick(() => this.submit());
        }, Button);
        Button.pop();
        Column.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(f41: Object): void {
    }
}
