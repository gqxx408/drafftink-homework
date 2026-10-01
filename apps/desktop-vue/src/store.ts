import { reactive } from 'vue'
import type { ClassDto, UserDto } from '@/types'

// 跨视图共享的轻量响应式状态（不引入 Pinia，保持脚手架最小依赖）。
//
// 安全约定（阶段 1.5 硬约束）：`teacherId` **绝不**存于前端、也绝不传给命令——
// 它由 Tauri 外壳登录后托管的会话态提供（`currentUser.id`）。前端仅持有
// `currentUser` 用于展示与路由守卫判断，写入命令的鉴权在 Rust 端完成。
export const store = reactive({
  /** 当前登录教师（未登录为 null），来自 Tauri 会话态或浏览器 Mock。 */
  currentUser: null as UserDto | null,
  /** 当前选中的班级（仅用于只读导航，不参与鉴权）。 */
  classId: 0,
  classes: [] as ClassDto[],
})
