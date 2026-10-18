if (!("finalizeConstruction" in ViewPU.prototype)) {
    Reflect.set(ViewPU.prototype, "finalizeConstruction", () => { });
}
interface StudentDetailPage_Params {
    pathStack?: NavPathStack;
    classId?: number;
    studentId?: number;
    d?: StudentDetail;
}
import { Skeleton, Space, Radius, TypeScale, Weight, Level } from "@bundle:com.drafftink.homework/entry/ets/common/Theme";
import type { StudentDetail, StudentRecord, PendingItem } from '../common/Models';
import { repo } from "@bundle:com.drafftink.homework/entry/ets/common/Repo";
import { classId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
import { takeStudentId, popPage } from "@bundle:com.drafftink.homework/entry/ets/common/Nav";
import { TopBar } from "@bundle:com.drafftink.homework/entry/ets/components/Chrome";
import { SectionHeader, StatCard } from "@bundle:com.drafftink.homework/entry/ets/components/Stats";
import { SeverityBadge } from "@bundle:com.drafftink.homework/entry/ets/components/Chips";
import { TimelineItem } from "@bundle:com.drafftink.homework/entry/ets/components/Rows";
/**
 * 空学生详情（占位）。
 *
 * ⚠️ 不能用 `{} as StudentDetail`：ArkTS 禁结构类型化（arkts-no-structural-typing），
 * 也禁无类型对象字面量。必须给一个**逐字段**满足接口的真对象。
 */
function emptyStudentDetail(): StudentDetail {
    return {
        studentId: 0,
        studentNumber: '',
        name: '',
        severity: null,
        stat: {
            assignmentCount: 0,
            submitted: 0,
            submittedRate: 0,
            correctionDone: 0,
            correctionRate: 0
        },
        pendingItems: [],
        history: []
    };
}
export class StudentDetailPage extends ViewPU {
    constructor(parent, params, __localStorage, elmtId = -1, paramsLambda = undefined, extraInfo) {
        super(parent, __localStorage, elmtId, extraInfo);
        if (typeof paramsLambda === "function") {
            this.paramsGenerator_ = paramsLambda;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__classId = new ObservedPropertySimplePU(1, this, "classId");
        this.__studentId = new ObservedPropertySimplePU(3, this, "studentId");
        this.__d = new ObservedPropertyObjectPU(emptyStudentDetail(), this, "d");
        this.setInitiallyProvidedValue(params);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(params: StudentDetailPage_Params) {
        if (params.classId !== undefined) {
            this.classId = params.classId;
        }
        if (params.studentId !== undefined) {
            this.studentId = params.studentId;
        }
        if (params.d !== undefined) {
            this.d = params.d;
        }
    }
    updateStateVars(params: StudentDetailPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(rmElmtId) {
        this.__pathStack.purgeDependencyOnElmtId(rmElmtId);
        this.__classId.purgeDependencyOnElmtId(rmElmtId);
        this.__studentId.purgeDependencyOnElmtId(rmElmtId);
        this.__d.purgeDependencyOnElmtId(rmElmtId);
    }
    aboutToBeDeleted() {
        this.__pathStack.aboutToBeDeleted();
        this.__classId.aboutToBeDeleted();
        this.__studentId.aboutToBeDeleted();
        this.__d.aboutToBeDeleted();
        SubscriberManager.Get().delete(this.id__());
        this.aboutToBeDeletedInternal();
    }
    private __pathStack: ObservedPropertyAbstractPU<NavPathStack>;
    get pathStack() {
        return this.__pathStack.get();
    }
    set pathStack(newValue: NavPathStack) {
        this.__pathStack.set(newValue);
    }
    private __classId: ObservedPropertySimplePU<number>;
    get classId() {
        return this.__classId.get();
    }
    set classId(newValue: number) {
        this.__classId.set(newValue);
    }
    private __studentId: ObservedPropertySimplePU<number>;
    get studentId() {
        return this.__studentId.get();
    }
    set studentId(newValue: number) {
        this.__studentId.set(newValue);
    }
    private __d: ObservedPropertyObjectPU<StudentDetail>;
    get d() {
        return this.__d.get();
    }
    set d(newValue: StudentDetail) {
        this.__d.set(newValue);
    }
    aboutToAppear() {
        // classId 取会话态（首启建班时已写入），不再从路由参数猜
        this.classId = classId();
        // 入参由 pushStudentDetail 存到模块级，这里取走即清空
        this.studentId = takeStudentId(this.studentId);
        this.d = repo().getStudent(this.classId, this.studentId);
    }
    /** 姓名取末字做头像圆形（原型用「王」） */
    private avatar(): string {
        return this.d.name ? this.d.name.substring(this.d.name.length - 1) : '?';
    }
    initialRender() {
        this.observeComponentCreation2((elmtId, isInitialRender) => {
            NavDestination.create(() => {
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create();
                }, Column);
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new TopBar(this, {
                                title: '学生详情',
                                showBack: true,
                                onBack: () => popPage(this.pathStack)
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 74, col: 9 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    title: '学生详情',
                                    showBack: true,
                                    onBack: () => popPage(this.pathStack)
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                title: '学生详情',
                                showBack: true
                            });
                        }
                    }, { name: "TopBar" });
                }
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Scroll.create();
                    Scroll.layoutWeight(1);
                    Scroll.scrollBar(BarState.Off);
                    Scroll.backgroundColor(Skeleton.BG);
                }, Scroll);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create({ space: Space.S6 });
                    Column.width('100%');
                    Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    /* ── 身份区：头像 + 姓名 + 预警 + 学号 ── */
                    Row.create({ space: Space.S4 });
                    /* ── 身份区：头像 + 姓名 + 预警 + 学号 ── */
                    Row.width('100%');
                }, Row);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(this.avatar());
                    Text.fontSize(TypeScale.TITLE_MD);
                    Text.fontWeight(Weight.SEMIBOLD);
                    Text.fontColor('#ffffff');
                    Text.width(48);
                    Text.height(48);
                    Text.textAlign(TextAlign.Center);
                    Text.backgroundColor(Skeleton.ACCENT);
                    Text.borderRadius(Radius.FULL);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create({ space: Space.S1 });
                    Column.alignItems(HorizontalAlign.Start);
                    Column.layoutWeight(1);
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Row.create({ space: Space.S2 });
                }, Row);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(this.d.name);
                    Text.fontSize(TypeScale.TITLE_LG);
                    Text.fontWeight(Weight.SEMIBOLD);
                    Text.fontColor(Skeleton.TEXT_PRIMARY);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    If.create();
                    if (this.d.severity) {
                        this.ifElseBranchUpdateFunction(0, () => {
                            {
                                this.observeComponentCreation2((elmtId, isInitialRender) => {
                                    if (isInitialRender) {
                                        let componentCall = new SeverityBadge(this, { severity: this.d.severity }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 100, col: 19 });
                                        ViewPU.create(componentCall);
                                        let paramsLambda = () => {
                                            return {
                                                severity: this.d.severity
                                            };
                                        };
                                        componentCall.paramsGenerator_ = paramsLambda;
                                    }
                                    else {
                                        this.updateStateVarsOfChildByElmtId(elmtId, {
                                            severity: this.d.severity
                                        });
                                    }
                                }, { name: "SeverityBadge" });
                            }
                        });
                    }
                    else {
                        this.ifElseBranchUpdateFunction(1, () => {
                        });
                    }
                }, If);
                If.pop();
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Text.create(`学号：${this.d.studentNumber}`);
                    Text.fontSize(TypeScale.BODY_SM);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                Column.pop();
                /* ── 身份区：头像 + 姓名 + 预警 + 学号 ── */
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    /* ── 三项统计 ── */
                    Row.create({ space: Space.S3 });
                    /* ── 三项统计 ── */
                    Row.width('100%');
                }, Row);
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new StatCard(this, {
                                label: '作业次数', value: `${this.d.stat ? this.d.stat.assignmentCount : 0}`,
                                subtext: '', accent: 'muted'
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 114, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    label: '作业次数',
                                    value: `${this.d.stat ? this.d.stat.assignmentCount : 0}`,
                                    subtext: '',
                                    accent: 'muted'
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                label: '作业次数', value: `${this.d.stat ? this.d.stat.assignmentCount : 0}`,
                                subtext: '', accent: 'muted'
                            });
                        }
                    }, { name: "StatCard" });
                }
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new StatCard(this, {
                                label: '提交率', value: `${this.d.stat ? this.d.stat.submittedRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.submitted}/${this.d.stat.assignmentCount}` : '',
                                accent: 'ok'
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 118, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    label: '提交率',
                                    value: `${this.d.stat ? this.d.stat.submittedRate : 0}%`,
                                    subtext: this.d.stat ? `${this.d.stat.submitted}/${this.d.stat.assignmentCount}` : '',
                                    accent: 'ok'
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                label: '提交率', value: `${this.d.stat ? this.d.stat.submittedRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.submitted}/${this.d.stat.assignmentCount}` : '',
                                accent: 'ok'
                            });
                        }
                    }, { name: "StatCard" });
                }
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new StatCard(this, {
                                label: '订正率', value: `${this.d.stat ? this.d.stat.correctionRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.correctionDone}/${this.d.stat.submitted}` : '',
                                accent: 'warn'
                            }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 123, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    label: '订正率',
                                    value: `${this.d.stat ? this.d.stat.correctionRate : 0}%`,
                                    subtext: this.d.stat ? `${this.d.stat.correctionDone}/${this.d.stat.submitted}` : '',
                                    accent: 'warn'
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                label: '订正率', value: `${this.d.stat ? this.d.stat.correctionRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.correctionDone}/${this.d.stat.submitted}` : '',
                                accent: 'warn'
                            });
                        }
                    }, { name: "StatCard" });
                }
                /* ── 三项统计 ── */
                Row.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    /* ── 订正追踪 ── */
                    Column.create();
                    /* ── 订正追踪 ── */
                    Column.width('100%');
                }, Column);
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new SectionHeader(this, { title: '订正追踪', linkText: '查看全部' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 133, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    title: '订正追踪',
                                    linkText: '查看全部'
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                title: '订正追踪', linkText: '查看全部'
                            });
                        }
                    }, { name: "SectionHeader" });
                }
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create({ space: Space.S3 });
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    // ⚠️ ArkTS 禁隐式 any：ForEach 的回调参数与 key 生成器都要显式标注类型
                    ForEach.create();
                    const forEachItemGenFunction = _item => {
                        const p = _item;
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            Row.create({ space: Space.S3 });
                            Row.width('100%');
                            Row.padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 });
                            Row.backgroundColor(Skeleton.PANEL);
                            Row.borderRadius(Radius.LG);
                        }, Row);
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            Text.create(p.subject.substring(0, 1));
                            Text.fontSize(TypeScale.BODY_MD);
                            Text.fontColor(Skeleton.TEXT_PRIMARY);
                            Text.width(28);
                            Text.height(28);
                            Text.textAlign(TextAlign.Center);
                            Text.backgroundColor(Skeleton.PANEL_2);
                            Text.borderRadius(Radius.FULL);
                        }, Text);
                        Text.pop();
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            Column.create({ space: 2 });
                            Column.alignItems(HorizontalAlign.Start);
                            Column.layoutWeight(1);
                        }, Column);
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            Text.create(p.title);
                            Text.fontSize(TypeScale.BODY_MD);
                            Text.fontColor(Skeleton.TEXT_PRIMARY);
                        }, Text);
                        Text.pop();
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            Text.create(p.dueHint);
                            Text.fontSize(TypeScale.LABEL_SM);
                            Text.fontColor(p.dueHint.indexOf('逾期') >= 0 ? Level.URGENT : Level.WARN);
                        }, Text);
                        Text.pop();
                        Column.pop();
                        this.observeComponentCreation2((elmtId, isInitialRender) => {
                            Text.create('›');
                            Text.fontSize(TypeScale.TITLE_MD);
                            Text.fontColor(Skeleton.TEXT_MUTED);
                        }, Text);
                        Text.pop();
                        Row.pop();
                    };
                    this.forEachUpdateFunction(elmtId, this.d.pendingItems ? this.d.pendingItems : [], forEachItemGenFunction, (p: PendingItem) => p.title, false, false);
                }, ForEach);
                // ⚠️ ArkTS 禁隐式 any：ForEach 的回调参数与 key 生成器都要显式标注类型
                ForEach.pop();
                Column.pop();
                /* ── 订正追踪 ── */
                Column.pop();
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    /* ── 作业历史时间轴 ── */
                    Column.create();
                    /* ── 作业历史时间轴 ── */
                    Column.width('100%');
                }, Column);
                {
                    this.observeComponentCreation2((elmtId, isInitialRender) => {
                        if (isInitialRender) {
                            let componentCall = new SectionHeader(this, { title: '作业历史' }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 170, col: 13 });
                            ViewPU.create(componentCall);
                            let paramsLambda = () => {
                                return {
                                    title: '作业历史'
                                };
                            };
                            componentCall.paramsGenerator_ = paramsLambda;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(elmtId, {
                                title: '作业历史'
                            });
                        }
                    }, { name: "SectionHeader" });
                }
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    Column.create();
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((elmtId, isInitialRender) => {
                    ForEach.create();
                    const forEachItemGenFunction = (_item, idx: number) => {
                        const r = _item;
                        {
                            this.observeComponentCreation2((elmtId, isInitialRender) => {
                                if (isInitialRender) {
                                    let componentCall = new TimelineItem(this, {
                                        data: r,
                                        isLast: idx === (this.d.history.length - 1)
                                    }, undefined, elmtId, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 173, col: 17 });
                                    ViewPU.create(componentCall);
                                    let paramsLambda = () => {
                                        return {
                                            data: r,
                                            isLast: idx === (this.d.history.length - 1)
                                        };
                                    };
                                    componentCall.paramsGenerator_ = paramsLambda;
                                }
                                else {
                                    this.updateStateVarsOfChildByElmtId(elmtId, {
                                        data: r,
                                        isLast: idx === (this.d.history.length - 1)
                                    });
                                }
                            }, { name: "TimelineItem" });
                        }
                    };
                    this.forEachUpdateFunction(elmtId, this.d.history ? this.d.history : [], forEachItemGenFunction, (r: StudentRecord) => `${r.assignmentId}`, true, false);
                }, ForEach);
                ForEach.pop();
                Column.pop();
                /* ── 作业历史时间轴 ── */
                Column.pop();
                Column.pop();
                Scroll.pop();
                Column.pop();
            }, { moduleName: "entry", pagePath: "entry/src/main/ets/pages/StudentDetail" });
            NavDestination.title('学生详情');
        }, NavDestination);
        NavDestination.pop();
    }
    rerender() {
        this.updateDirtyElements();
    }
    public __resetStateVarsOnReuse__Internal(params: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
