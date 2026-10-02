import { createRouter, createWebHashHistory } from 'vue-router'
import ClassesView from '@/views/ClassesView.vue'
import GradesView from '@/views/GradesView.vue'
import WarningsView from '@/views/WarningsView.vue'
import MistakeView from '@/views/MistakeView.vue'
import KpManageView from '@/views/KpManageView.vue'
import HeatmapView from '@/views/HeatmapView.vue'
import LoginView from '@/views/LoginView.vue'
import { store } from '@/store'

// 用 hash 路由：Tauri 加载静态 dist 时没有服务端，history 路由会 404。
const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: '/', redirect: '/classes' },
    { path: '/login', name: 'login', component: LoginView },
    { path: '/classes', name: 'classes', component: ClassesView },
    { path: '/grades', name: 'grades', component: GradesView },
    { path: '/warnings', name: 'warnings', component: WarningsView },
    { path: '/mistakes', name: 'mistakes', component: MistakeView },
    { path: '/heatmap', name: 'heatmap', component: HeatmapView },
    { path: '/kp-manage', name: 'kp-manage', component: KpManageView },
  ],
})

// 路由守卫：未登录拦截到 /login（Tauri 与浏览器 Mock 同一套逻辑）。
// 写入命令的越权拦截在 Rust 端完成，这里只做「是否已登录」的门面判断。
router.beforeEach((to) => {
  if (to.path === '/login') return true
  if (!store.currentUser) return { path: '/login', query: { redirect: to.fullPath } }
  return true
})

export default router
