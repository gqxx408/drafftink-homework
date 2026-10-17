/**
 * 会话态：当前班级 id。
 *
 * 为什么需要它：5 个页面原来都硬编码 `repo().getXxx(1)`，那在首启建班后是**错的**——
 * 新班的 class_id 由 driver 自增决定（空库下是 1，但库里已有数据时就未必）。
 * 所以建班成功后必须把真实 id 存进来，后续页面只认这里。
 */
let currentClassId: number = 0;
/** 建班/导入成功后调用 */
export function setClassId(id: number): void {
    currentClassId = id;
}
/** 页面取当前班级；0 = 还没建班（应走 Setup 页） */
export function classId(): number {
    return currentClassId;
}
/** 是否已完成首启 */
export function hasClass(): boolean {
    return currentClassId > 0;
}
