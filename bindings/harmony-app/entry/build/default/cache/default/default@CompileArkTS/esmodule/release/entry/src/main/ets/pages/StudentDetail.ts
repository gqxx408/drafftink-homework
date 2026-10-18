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
    constructor(d47, e47, f47, g47 = -1, h47 = undefined, i47) {
        super(d47, f47, g47, i47);
        if (typeof h47 === "function") {
            this.paramsGenerator_ = h47;
        }
        this.__pathStack = this.initializeConsume('pathStack', "pathStack");
        this.__classId = new ObservedPropertySimplePU(1, this, "classId");
        this.__studentId = new ObservedPropertySimplePU(3, this, "studentId");
        this.__d = new ObservedPropertyObjectPU(emptyStudentDetail(), this, "d");
        this.setInitiallyProvidedValue(e47);
        this.finalizeConstruction();
    }
    setInitiallyProvidedValue(c47: StudentDetailPage_Params) {
        if (c47.classId !== undefined) {
            this.classId = c47.classId;
        }
        if (c47.studentId !== undefined) {
            this.studentId = c47.studentId;
        }
        if (c47.d !== undefined) {
            this.d = c47.d;
        }
    }
    updateStateVars(b47: StudentDetailPage_Params) {
    }
    purgeVariableDependenciesOnElmtId(a47) {
        this.__pathStack.purgeDependencyOnElmtId(a47);
        this.__classId.purgeDependencyOnElmtId(a47);
        this.__studentId.purgeDependencyOnElmtId(a47);
        this.__d.purgeDependencyOnElmtId(a47);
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
    set pathStack(z46: NavPathStack) {
        this.__pathStack.set(z46);
    }
    private __classId: ObservedPropertySimplePU<number>;
    get classId() {
        return this.__classId.get();
    }
    set classId(y46: number) {
        this.__classId.set(y46);
    }
    private __studentId: ObservedPropertySimplePU<number>;
    get studentId() {
        return this.__studentId.get();
    }
    set studentId(x46: number) {
        this.__studentId.set(x46);
    }
    private __d: ObservedPropertyObjectPU<StudentDetail>;
    get d() {
        return this.__d.get();
    }
    set d(w46: StudentDetail) {
        this.__d.set(w46);
    }
    aboutToAppear() {
        this.classId = classId();
        this.studentId = takeStudentId(this.studentId);
        this.d = repo().getStudent(this.classId, this.studentId);
    }
    private avatar(): string {
        return this.d.name ? this.d.name.substring(this.d.name.length - 1) : '?';
    }
    initialRender() {
        this.observeComponentCreation2((l43, m43) => {
            NavDestination.create(() => {
                this.observeComponentCreation2((u46, v46) => {
                    Column.create();
                }, Column);
                {
                    this.observeComponentCreation2((q46, r46) => {
                        if (r46) {
                            let s46 = new TopBar(this, {
                                title: '学生详情',
                                showBack: true,
                                onBack: () => popPage(this.pathStack)
                            }, undefined, q46, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 74, col: 9 });
                            ViewPU.create(s46);
                            let t46 = () => {
                                return {
                                    title: '学生详情',
                                    showBack: true,
                                    onBack: () => popPage(this.pathStack)
                                };
                            };
                            s46.paramsGenerator_ = t46;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(q46, {
                                title: '学生详情',
                                showBack: true
                            });
                        }
                    }, { name: "TopBar" });
                }
                this.observeComponentCreation2((o46, p46) => {
                    Scroll.create();
                    Scroll.layoutWeight(1);
                    Scroll.scrollBar(BarState.Off);
                    Scroll.backgroundColor(Skeleton.BG);
                }, Scroll);
                this.observeComponentCreation2((m46, n46) => {
                    Column.create({ space: Space.S6 });
                    Column.width('100%');
                    Column.padding({ left: Space.S4, right: Space.S4, top: Space.S2, bottom: Space.S6 });
                }, Column);
                this.observeComponentCreation2((k46, l46) => {
                    Row.create({ space: Space.S4 });
                    Row.width('100%');
                }, Row);
                this.observeComponentCreation2((i46, j46) => {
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
                this.observeComponentCreation2((g46, h46) => {
                    Column.create({ space: Space.S1 });
                    Column.alignItems(HorizontalAlign.Start);
                    Column.layoutWeight(1);
                }, Column);
                this.observeComponentCreation2((e46, f46) => {
                    Row.create({ space: Space.S2 });
                }, Row);
                this.observeComponentCreation2((c46, d46) => {
                    Text.create(this.d.name);
                    Text.fontSize(TypeScale.TITLE_LG);
                    Text.fontWeight(Weight.SEMIBOLD);
                    Text.fontColor(Skeleton.TEXT_PRIMARY);
                }, Text);
                Text.pop();
                this.observeComponentCreation2((w45, x45) => {
                    If.create();
                    if (this.d.severity) {
                        this.ifElseBranchUpdateFunction(0, () => {
                            {
                                this.observeComponentCreation2((y45, z45) => {
                                    if (z45) {
                                        let a46 = new SeverityBadge(this, { severity: this.d.severity }, undefined, y45, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 100, col: 19 });
                                        ViewPU.create(a46);
                                        let b46 = () => {
                                            return {
                                                severity: this.d.severity
                                            };
                                        };
                                        a46.paramsGenerator_ = b46;
                                    }
                                    else {
                                        this.updateStateVarsOfChildByElmtId(y45, {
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
                this.observeComponentCreation2((u45, v45) => {
                    Text.create(`学号：${this.d.studentNumber}`);
                    Text.fontSize(TypeScale.BODY_SM);
                    Text.fontColor(Skeleton.TEXT_MUTED);
                }, Text);
                Text.pop();
                Column.pop();
                Row.pop();
                this.observeComponentCreation2((s45, t45) => {
                    Row.create({ space: Space.S3 });
                    Row.width('100%');
                }, Row);
                {
                    this.observeComponentCreation2((o45, p45) => {
                        if (p45) {
                            let q45 = new StatCard(this, {
                                label: '作业次数', value: `${this.d.stat ? this.d.stat.assignmentCount : 0}`,
                                subtext: '', accent: 'muted'
                            }, undefined, o45, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 114, col: 13 });
                            ViewPU.create(q45);
                            let r45 = () => {
                                return {
                                    label: '作业次数',
                                    value: `${this.d.stat ? this.d.stat.assignmentCount : 0}`,
                                    subtext: '',
                                    accent: 'muted'
                                };
                            };
                            q45.paramsGenerator_ = r45;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(o45, {
                                label: '作业次数', value: `${this.d.stat ? this.d.stat.assignmentCount : 0}`,
                                subtext: '', accent: 'muted'
                            });
                        }
                    }, { name: "StatCard" });
                }
                {
                    this.observeComponentCreation2((k45, l45) => {
                        if (l45) {
                            let m45 = new StatCard(this, {
                                label: '提交率', value: `${this.d.stat ? this.d.stat.submittedRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.submitted}/${this.d.stat.assignmentCount}` : '',
                                accent: 'ok'
                            }, undefined, k45, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 118, col: 13 });
                            ViewPU.create(m45);
                            let n45 = () => {
                                return {
                                    label: '提交率',
                                    value: `${this.d.stat ? this.d.stat.submittedRate : 0}%`,
                                    subtext: this.d.stat ? `${this.d.stat.submitted}/${this.d.stat.assignmentCount}` : '',
                                    accent: 'ok'
                                };
                            };
                            m45.paramsGenerator_ = n45;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(k45, {
                                label: '提交率', value: `${this.d.stat ? this.d.stat.submittedRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.submitted}/${this.d.stat.assignmentCount}` : '',
                                accent: 'ok'
                            });
                        }
                    }, { name: "StatCard" });
                }
                {
                    this.observeComponentCreation2((g45, h45) => {
                        if (h45) {
                            let i45 = new StatCard(this, {
                                label: '订正率', value: `${this.d.stat ? this.d.stat.correctionRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.correctionDone}/${this.d.stat.submitted}` : '',
                                accent: 'warn'
                            }, undefined, g45, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 123, col: 13 });
                            ViewPU.create(i45);
                            let j45 = () => {
                                return {
                                    label: '订正率',
                                    value: `${this.d.stat ? this.d.stat.correctionRate : 0}%`,
                                    subtext: this.d.stat ? `${this.d.stat.correctionDone}/${this.d.stat.submitted}` : '',
                                    accent: 'warn'
                                };
                            };
                            i45.paramsGenerator_ = j45;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(g45, {
                                label: '订正率', value: `${this.d.stat ? this.d.stat.correctionRate : 0}%`,
                                subtext: this.d.stat ? `${this.d.stat.correctionDone}/${this.d.stat.submitted}` : '',
                                accent: 'warn'
                            });
                        }
                    }, { name: "StatCard" });
                }
                Row.pop();
                this.observeComponentCreation2((e45, f45) => {
                    Column.create();
                    Column.width('100%');
                }, Column);
                {
                    this.observeComponentCreation2((a45, b45) => {
                        if (b45) {
                            let c45 = new SectionHeader(this, { title: '订正追踪', linkText: '查看全部' }, undefined, a45, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 133, col: 13 });
                            ViewPU.create(c45);
                            let d45 = () => {
                                return {
                                    title: '订正追踪',
                                    linkText: '查看全部'
                                };
                            };
                            c45.paramsGenerator_ = d45;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(a45, {
                                title: '订正追踪', linkText: '查看全部'
                            });
                        }
                    }, { name: "SectionHeader" });
                }
                this.observeComponentCreation2((y44, z44) => {
                    Column.create({ space: Space.S3 });
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((g44, h44) => {
                    ForEach.create();
                    const i44 = k44 => {
                        const l44 = k44;
                        this.observeComponentCreation2((w44, x44) => {
                            Row.create({ space: Space.S3 });
                            Row.width('100%');
                            Row.padding({ left: Space.S3, right: Space.S3, top: Space.S3, bottom: Space.S3 });
                            Row.backgroundColor(Skeleton.PANEL);
                            Row.borderRadius(Radius.LG);
                        }, Row);
                        this.observeComponentCreation2((u44, v44) => {
                            Text.create(l44.subject.substring(0, 1));
                            Text.fontSize(TypeScale.BODY_MD);
                            Text.fontColor(Skeleton.TEXT_PRIMARY);
                            Text.width(28);
                            Text.height(28);
                            Text.textAlign(TextAlign.Center);
                            Text.backgroundColor(Skeleton.PANEL_2);
                            Text.borderRadius(Radius.FULL);
                        }, Text);
                        Text.pop();
                        this.observeComponentCreation2((s44, t44) => {
                            Column.create({ space: 2 });
                            Column.alignItems(HorizontalAlign.Start);
                            Column.layoutWeight(1);
                        }, Column);
                        this.observeComponentCreation2((q44, r44) => {
                            Text.create(l44.title);
                            Text.fontSize(TypeScale.BODY_MD);
                            Text.fontColor(Skeleton.TEXT_PRIMARY);
                        }, Text);
                        Text.pop();
                        this.observeComponentCreation2((o44, p44) => {
                            Text.create(l44.dueHint);
                            Text.fontSize(TypeScale.LABEL_SM);
                            Text.fontColor(l44.dueHint.indexOf('逾期') >= 0 ? Level.URGENT : Level.WARN);
                        }, Text);
                        Text.pop();
                        Column.pop();
                        this.observeComponentCreation2((m44, n44) => {
                            Text.create('›');
                            Text.fontSize(TypeScale.TITLE_MD);
                            Text.fontColor(Skeleton.TEXT_MUTED);
                        }, Text);
                        Text.pop();
                        Row.pop();
                    };
                    this.forEachUpdateFunction(g44, this.d.pendingItems ? this.d.pendingItems : [], i44, (j44: PendingItem) => j44.title, false, false);
                }, ForEach);
                ForEach.pop();
                Column.pop();
                Column.pop();
                this.observeComponentCreation2((e44, f44) => {
                    Column.create();
                    Column.width('100%');
                }, Column);
                {
                    this.observeComponentCreation2((a44, b44) => {
                        if (b44) {
                            let c44 = new SectionHeader(this, { title: '作业历史' }, undefined, a44, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 170, col: 13 });
                            ViewPU.create(c44);
                            let d44 = () => {
                                return {
                                    title: '作业历史'
                                };
                            };
                            c44.paramsGenerator_ = d44;
                        }
                        else {
                            this.updateStateVarsOfChildByElmtId(a44, {
                                title: '作业历史'
                            });
                        }
                    }, { name: "SectionHeader" });
                }
                this.observeComponentCreation2((y43, z43) => {
                    Column.create();
                    Column.width('100%');
                }, Column);
                this.observeComponentCreation2((n43, o43) => {
                    ForEach.create();
                    const p43 = (r43, s43: number) => {
                        const t43 = r43;
                        {
                            this.observeComponentCreation2((u43, v43) => {
                                if (v43) {
                                    let w43 = new TimelineItem(this, {
                                        data: t43,
                                        isLast: s43 === (this.d.history.length - 1)
                                    }, undefined, u43, () => { }, { page: "entry/src/main/ets/pages/StudentDetail.ets", line: 173, col: 17 });
                                    ViewPU.create(w43);
                                    let x43 = () => {
                                        return {
                                            data: t43,
                                            isLast: s43 === (this.d.history.length - 1)
                                        };
                                    };
                                    w43.paramsGenerator_ = x43;
                                }
                                else {
                                    this.updateStateVarsOfChildByElmtId(u43, {
                                        data: t43,
                                        isLast: s43 === (this.d.history.length - 1)
                                    });
                                }
                            }, { name: "TimelineItem" });
                        }
                    };
                    this.forEachUpdateFunction(n43, this.d.history ? this.d.history : [], p43, (q43: StudentRecord) => `${q43.assignmentId}`, true, false);
                }, ForEach);
                ForEach.pop();
                Column.pop();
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
    public __resetStateVarsOnReuse__Internal(k43: Object): void {
        this.__reInitializeConsume__Internal('pathStack', "pathStack");
    }
}
