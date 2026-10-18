<script setup lang="ts">
// 应用外壳：左侧边栏 + 右侧主区（源：desktop-homework-ui 的侧边栏布局）。
// 登录态 / 班级列表 / 预警角标在挂载时一次性取好，侧边栏与各页面共用。
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppSidebar from '@/components/AppSidebar.vue'
import { currentUser, listClasses, getWarnings } from '@/api'
import { store } from '@/store'

const route = useRoute()
const router = useRouter()
const alertCount = ref(0)

onMounted(async () => {
  try {
    const u = await currentUser()
    store.currentUser = u
    // 班级列表：侧边栏副标题 + 各页的班级上下文都读 store。
    try {
      store.classes = await listClasses()
      if (store.classes.length && !store.classId) store.classId = store.classes[0].id
    } catch {
      /* 班级列表失败不阻断主流程 */
    }
    // 已登录却停在登录页 → 进概览
    if (u && router.currentRoute.value.path === '/login') {
      router.replace('/dashboard')
    }
    // 预警角标（尽力而为）：Open 预警数，失败静默（角标不显示而已）。
    if (store.classId) {
      try {
        const ws = await getWarnings(store.classId)
        alertCount.value = ws.filter((w) => w.status === 'Open').length
      } catch {
        /* 忽略 */
      }
    }
  } catch {
    store.currentUser = null
  }
})
</script>

<template>
  <!-- 登录页全屏展示（不带侧边栏）；其余页面走「侧边栏 + 主区」外壳 -->
  <div v-if="route.path === '/login'" class="login-host">
    <RouterView />
  </div>
  <div v-else class="app-shell">
    <AppSidebar :alert-count="alertCount" />
    <main class="main-area">
      <RouterView />
    </main>
  </div>
</template>

<style scoped>
.login-host {
  height: 100%;
  overflow: auto;
}
</style>
