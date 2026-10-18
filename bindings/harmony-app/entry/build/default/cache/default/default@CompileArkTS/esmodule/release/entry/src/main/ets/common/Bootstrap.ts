import type { HomeworkCore } from "@app:com.drafftink.homework/entry/homework_harmony_napi";
import { setClassId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
let core: HomeworkCore | null = null;
export function setCore(m: HomeworkCore | null): void {
    core = m;
}
export function hasAnyClass(): boolean {
    if (core === null) {
        return false;
    }
    return core.hasAnyClass();
}
export function createClass(k: string): number {
    if (core === null) {
        throw new Error('Core 未初始化，无法建班');
    }
    const l = core.addClassSync(k);
    setClassId(l);
    return l;
}
export function importStudents(h: number, i: string): number {
    if (core === null) {
        throw new Error('Core 未初始化，无法导入学生');
    }
    const j = parseRoster(i);
    if (j.length === 0) {
        return 0;
    }
    return core.importStudentsSync(h, j);
}
export function parseRoster(a: string): Array<[
    string,
    string
]> {
    const b: Array<[
        string,
        string
    ]> = [];
    const c: string[] = a.split('\n');
    for (const d of c) {
        const e: string = d.trim();
        if (e.length === 0 || e.startsWith('#')) {
            continue;
        }
        const f: string[] = e.split(/[\s,，]+/)
            .filter((g: string) => g.length > 0);
        if (f.length < 2) {
            continue;
        }
        b.push([f[0], f[1]]);
    }
    return b;
}
