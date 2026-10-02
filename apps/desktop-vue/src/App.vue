<script setup lang="ts">
import { onMounted } from 'vue'
import { useRouter } from 'vue-router'
import ClassSelector from '@/components/ClassSelector.vue'
import { currentUser, logout } from '@/api'
import { store } from '@/store'
import { isTauri } from '@/api'

const router = useRouter()

onMounted(async () => {
  // 启动即向 Tauri 会话态（或 Mock）取当前登录教师，驱动路由守卫与顶栏展示。
  try {
    const u = await currentUser()
    store.currentUser = u
    // 已登录却停在登录页 → 直接进入班级页
    if (u && router.currentRoute.value.path === '/login') {
      router.replace('/classes')
    }
  } catch {
    store.currentUser = null
  }
})

async function doLogout() {
  await logout()
  store.currentUser = null
  router.replace('/login')
}
</script>

<template>
  <div class="app-shell">
    <header class="topbar">
      <div class="brand">drafftink 作业管理 · 可编辑网格</div>
      <ClassSelector />
      <nav class="tabs">
        <RouterLink to="/classes">班级</RouterLink>
        <RouterLink to="/grades">成绩矩阵</RouterLink>
        <RouterLink to="/warnings">预警</RouterLink>
        <RouterLink to="/mistakes">错题</RouterLink>
        <RouterLink to="/heatmap">热力图</RouterLink>
        <RouterLink to="/kp-manage">知识点</RouterLink>
      </nav>
      <span class="spacer" />
      <span v-if="store.currentUser" class="user">
        {{ store.currentUser.displayName }}
        <button class="logout" @click="doLogout">退出</button>
      </span>
      <span class="mode" :class="isTauri ? 'mode-tauri' : 'mode-dev'">
        {{ isTauri ? 'Tauri · 实数据' : '浏览器 · Mock' }}
      </span>
    </header>
    <main class="content">
      <RouterView />
    </main>
  </div>
</template>

<style scoped>
.app-shell {
  display: flex;
  flex-direction: column;
  height: 100%;
}
.topbar {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 10px 16px;
  background: var(--panel);
  border-bottom: 1px solid var(--border);
}
.brand {
  font-weight: 600;
  letter-spacing: 0.3px;
}
.tabs {
  display: flex;
  gap: 8px;
}
.tabs a {
  padding: 6px 12px;
  border-radius: 8px;
  color: var(--muted);
  border: 1px solid transparent;
}
.tabs a.router-link-active {
  color: var(--text);
  background: var(--panel-2);
  border-color: var(--border);
}
.spacer {
  flex: 1;
}
.user {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--text);
}
.logout {
  padding: 3px 8px;
  border-radius: 7px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--muted);
  cursor: pointer;
  font-size: 12px;
}
.mode {
  margin-left: 4px;
  font-size: 12px;
  padding: 4px 10px;
  border-radius: 999px;
}
.mode-tauri {
  background: rgba(140, 233, 154, 0.15);
  color: var(--ok);
}
.mode-dev {
  background: rgba(255, 209, 102, 0.15);
  color: var(--warn);
}
.content {
  flex: 1;
  overflow: auto;
  padding: 16px;
}
</style>
