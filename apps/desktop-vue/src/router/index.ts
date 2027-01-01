import { createRouter, createWebHashHistory } from 'vue-router'
import DashboardView from '@/views/DashboardView.vue'
import AssignmentListView from '@/views/AssignmentListView.vue'
import AssignmentDetailView from '@/views/AssignmentDetailView.vue'
import StudentProfileView from '@/views/StudentProfileView.vue'
import AlertsView from '@/views/AlertsView.vue'
import AnalyzerView from '@/views/AnalyzerView.vue'
import ClassesView from '@/views/ClassesView.vue'
import GradesView from '@/views/GradesView.vue'
import MistakeView from '@/views/MistakeView.vue'
import KpManageView from '@/views/KpManageView.vue'
import IntegrationView from '@/views/IntegrationView.vue'
import HeatmapView from '@/views/HeatmapView.vue'
import SubmissionHeatmapView from '@/views/SubmissionHeatmapView.vue'
import LoginView from '@/views/LoginView.vue'
import { store } from '@/store'

// 用 hash 路由：Tauri 加载静态 dist 时没有服务端，history 路由会 404。
const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: '/', redirect: '/dashboard' },
    { path: '/login', name: 'login', component: LoginView },
    // ── 重构后的五个主页面（源：desktop-homework-ui/pages）──
    { path: '/dashboard', name: 'dashboard', component: DashboardView },
    { path: '/assignments', name: 'assignments', component: AssignmentListView },
    { path: '/assignments/:id', name: 'assignment-detail', component: AssignmentDetailView },
    { path: '/students/:id', name: 'student-profile', component: StudentProfileView },
    { path: '/alerts', name: 'alerts', component: AlertsView },
    // 本地成绩分析仪（G9：成绩表 → 单文件 HTML 报告）
    { path: '/analyzer', name: 'analyzer', component: AnalyzerView },
    // ── 既有功能页（侧边栏「数据分析」组直达）──
    { path: '/classes', name: 'classes', component: ClassesView },
    { path: '/grades', name: 'grades', component: GradesView },
    { path: '/mistakes', name: 'mistakes', component: MistakeView },
    { path: '/heatmap', name: 'heatmap', component: HeatmapView },
    { path: '/submissions', name: 'submissions', component: SubmissionHeatmapView },
    { path: '/kp-manage', name: 'kp-manage', component: KpManageView },
    { path: '/integration', name: 'integration', component: IntegrationView },
    // 旧「预警」路由改为跳转新的预警工作台（保留外链兼容）。
    { path: '/warnings', redirect: '/alerts' },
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
