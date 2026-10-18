let currentClassId: number = 0;
export function setClassId(y3: number): void {
    currentClassId = y3;
}
export function classId(): number {
    return currentClassId;
}
export function hasClass(): boolean {
    return currentClassId > 0;
}
