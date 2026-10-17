import type { HomeworkCore } from "@app:com.drafftink.homework/entry/homework_harmony_napi";
import { setClassId } from "@bundle:com.drafftink.homework/entry/ets/common/Session";
let core: HomeworkCore | null = null;
/** 由 EntryAbility 在建 Core 后调用 */
export function setCore(c: HomeworkCore | null): void {
    core = c;
}
/** 库里有任何班级吗？false → 首启，应跳 Setup 页 */
export function hasAnyClass(): boolean {
    if (core === null) {
        return false;
    }
    return core.hasAnyClass();
}
/**
 * 建班，返回 class_id。
 *
 * ⚠️ 不传 teacher_id：归属由 Rust 驱动决定（提示词 §6「teacher_id 绝不来自前端」）。
 */
export function createClass(name: string): number {
    if (core === null) {
        throw new Error('Core 未初始化，无法建班');
    }
    const id = core.addClassSync(name);
    setClassId(id);
    return id;
}
/**
 * 批量导入学生。`rosterText` 每行一条，格式 `学号 姓名` 或 `学号,姓名`。
 *
 * 返回成功导入条数。班内学号重复会抛 `CoreError`（Conflict）——
 * **不静默跳过**，否则老师以为导全了，实际少人。
 */
export function importStudents(classId: number, rosterText: string): number {
    if (core === null) {
        throw new Error('Core 未初始化，无法导入学生');
    }
    const students = parseRoster(rosterText);
    if (students.length === 0) {
        return 0;
    }
    return core.importStudentsSync(classId, students);
}
/**
 * 解析名单文本 → `[学号, 姓名]` 对。
 *
 * 支持分隔：空格（任意多个）/ 制表符 / 逗号 / 中文逗号。
 * 空行与 `#` 开头的注释行跳过。只有学号没有姓名的行跳过（并说明原因）。
 */
export function parseRoster(text: string): Array<[
    string,
    string
]> {
    const out: Array<[
        string,
        string
    ]> = [];
    const lines: string[] = text.split('\n');
    for (const raw of lines) {
        const line: string = raw.trim();
        if (line.length === 0 || line.startsWith('#')) {
            continue;
        }
        // 按 空白/逗号/中文逗号 切
        const parts: string[] = line
            .split(/[\s,，]+/)
            .filter((p: string) => p.length > 0);
        if (parts.length < 2) {
            // 只有学号没姓名——跳过比猜一个好
            continue;
        }
        out.push([parts[0], parts[1]]);
    }
    return out;
}
