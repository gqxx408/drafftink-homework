// 是否运行在 Tauri 运行时内（而非普通浏览器 dev server）。
// 在浏览器里 `npm run dev` 打开 localhost:5173 时走 mock 数据，
// 被 Tauri 外壳加载 dist 时走真实 `invoke`。
export const isTauri =
  typeof window !== 'undefined' &&
  ('__TAURI_INTERNALS__' in window || '__TAURI__' in window)
