<script setup lang="ts">
// 侧边栏外壳（源：desktop-homework-ui/pages 的 sidebar 变体，统一为「路由一一对应」版）。
// 7 个导航项分别指向 dashboard / assignments / alerts / grades / mistakes / heatmap / kp-manage，
// 另加「班级与学生」通往班级管理页。类名收在 styles.css 的 .app-sidebar 作用域（不与旧视图冲突）。
import { computed } from 'vue'
import { useRouter } from 'vue-router'
import { store } from '@/store'
import { logout } from '@/api'

const props = defineProps<{ alertCount?: number }>()

const router = useRouter()

const className = computed(
  () => store.classes.find((c) => c.id === store.classId)?.name ?? '全部班级',
)

async function doLogout() {
  await logout()
  store.currentUser = null
  router.replace('/login')
}

// lucide 风格内联图标（stroke=currentColor，随文字变色）
const ICONS: Record<string, string> = {
  grid: '<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/>',
  check:
    '<path d="M9 11l3 3L22 4"/><path d="M21 12v7a2 2 0 01-2 2H5a2 2 0 01-2-2V5a2 2 0 012-2h11"/>',
  alert:
    '<path d="M10.29 3.86L1.82 18a2 2 0 001.71 3h16.94a2 2 0 001.71-3L13.71 3.86a2 2 0 00-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/>',
  users:
    '<path d="M17 21v-2a4 4 0 00-4-4H5a4 4 0 00-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 00-3-3.87"/><path d="M16 3.13a4 4 0 010 7.75"/>',
  bar: '<line x1="18" y1="20" x2="18" y2="10"/><line x1="12" y1="20" x2="12" y2="4"/><line x1="6" y1="20" x2="6" y2="14"/>',
  pie: '<path d="M21.21 15.89A10 10 0 118 2.83"/><path d="M22 12A10 10 0 0012 2v10z"/>',
  calendar:
    '<rect x="3" y="4" width="18" height="18" rx="2"/><line x1="16" y1="2" x2="16" y2="6"/><line x1="8" y1="2" x2="8" y2="6"/><line x1="3" y1="10" x2="21" y2="10"/>',
  target:
    '<circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="6"/><circle cx="12" cy="12" r="2"/>',
  trend:
    '<polyline points="23 6 13.5 15.5 8.5 10.5 1 18"/><polyline points="17 6 23 6 23 12"/>',
  link: '<path d="M10 13a5 5 0 007.54.54l3-3a5 5 0 00-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 00-7.54-.54l-3 3a5 5 0 007.07 7.07l1.71-1.71"/>',
}

const groups: { title: string; items: { to: string; label: string; icon: string; badge?: boolean }[] }[] = [
  {
    title: '主菜单',
    items: [
      { to: '/dashboard', label: '概览', icon: 'grid' },
      { to: '/assignments', label: '作业列表', icon: 'check' },
      { to: '/submissions', label: '交作业图谱', icon: 'calendar' },
      { to: '/alerts', label: '预警中心', icon: 'alert', badge: true },
      { to: '/classes', label: '班级与学生', icon: 'users' },
    ],
  },
  {
    title: '数据分析',
    items: [
      { to: '/analyzer', label: '成绩分析', icon: 'trend' },
      { to: '/grades', label: '成绩矩阵', icon: 'bar' },
      { to: '/mistakes', label: '错题分析', icon: 'pie' },
      { to: '/heatmap', label: '热力图', icon: 'calendar' },
      { to: '/kp-manage', label: '知识点', icon: 'target' },
      { to: '/integration', label: '产品互联', icon: 'link' },
    ],
  },
]
</script>

<template>
  <aside class="app-sidebar">
    <div class="sidebar-logo">
      <div class="sidebar-logo-icon">作</div>
      <div>
        <div class="sidebar-logo-text">作业追踪</div>
        <div class="sidebar-logo-sub">{{ className }}</div>
      </div>
    </div>

    <nav class="sidebar-nav">
      <template v-for="g in groups" :key="g.title">
        <div class="sidebar-section-title">{{ g.title }}</div>
        <RouterLink
          v-for="it in g.items"
          :key="it.to"
          :to="it.to"
          class="sidebar-item"
          active-class="active"
        >
          <span class="sidebar-icon">
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
              width="18"
              height="18"
              v-html="ICONS[it.icon]"
            ></svg>
          </span>
          <span>{{ it.label }}</span>
          <span v-if="it.badge && props.alertCount && props.alertCount > 0" class="sidebar-badge">
            {{ props.alertCount }}
          </span>
        </RouterLink>
      </template>
    </nav>

    <div class="sidebar-user">
      <div class="avatar">{{ store.currentUser?.displayName?.charAt(0) ?? '师' }}</div>
      <span class="uname">{{ store.currentUser?.displayName ?? '未登录' }}</span>
      <button class="logout" @click="doLogout">退出</button>
    </div>
  </aside>
</template>
