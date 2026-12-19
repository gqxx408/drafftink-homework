<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { login, register, getHubApiUrl, setHubApiUrl } from '@/api'
import { store } from '@/store'
import type { HubApiUrlConfig } from '@/types'

type Mode = 'login' | 'register'

const router = useRouter()
const route = useRoute()

/** 登录 / 注册 两个互斥形态：登录不需要填显示名，注册才需要。 */
const mode = ref<Mode>('login')

// 不预填任何值：留空由用户输入，提交前在 doLogin/doRegister 里校验。
const username = ref('')
const password = ref('')
const displayName = ref('')
const error = ref('')
const busy = ref(false)

// 服务器地址配置：留空 = 单机模式；填了 = C/S 模式连服务端。
const hubUrl = ref('')
const hubSource = ref<HubApiUrlConfig['source']>('none')
const hubSaved = ref(false)
const hubMsg = ref('')

onMounted(async () => {
  // 已登录则直接进班级页（避免停留在登录页）
  if (store.currentUser) router.replace('/classes')
  try {
    const cfg = await getHubApiUrl()
    hubUrl.value = cfg.url
    hubSource.value = cfg.source
  } catch {
    /* 读不到就当单机模式，不阻断登录 */
  }
})

async function saveHubUrl() {
  hubMsg.value = ''
  try {
    await setHubApiUrl(hubUrl.value.trim())
    hubSaved.value = true
    // 当前进程的环境变量不会变（Mode 启动时读一次），但配置已落盘；
    // 立即把来源标记为 config，让老师看到「已保存、待重启」而不是仍显示单机。
    hubSource.value = hubUrl.value.trim() ? 'config' : 'none'
    hubMsg.value = hubUrl.value.trim()
      ? '已保存。请关闭并重新打开软件，新地址才会生效。'
      : '已清空，重启后将回到单机模式。'
  } catch (e) {
    hubMsg.value = '保存失败：' + String(e)
  }
}

function switchTo(m: Mode) {
  mode.value = m
  error.value = ''
}

async function doLogin() {
  error.value = ''
  if (!username.value.trim() || !password.value) {
    error.value = '请输入用户名和密码'
    return
  }
  busy.value = true
  try {
    const u = await login(username.value.trim(), password.value)
    store.currentUser = u
    router.replace((route.query.redirect as string) || '/classes')
  } catch (e) {
    error.value = '登录失败：' + String(e)
  } finally {
    busy.value = false
  }
}

async function doRegister() {
  error.value = ''
  if (!username.value.trim() || !password.value) {
    error.value = '请输入用户名和密码'
    return
  }
  if (!displayName.value.trim()) {
    error.value = '注册需要填写显示名'
    return
  }
  busy.value = true
  try {
    const u = await register(
      username.value.trim(),
      password.value,
      displayName.value.trim(),
    )
    store.currentUser = u
    router.replace((route.query.redirect as string) || '/classes')
  } catch (e) {
    error.value = '注册失败：' + String(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="login-wrap">
    <div class="card">
      <h1>drafftink 作业管理</h1>
      <p class="sub">Rust · Axum · Tauri 全栈 · 教师登录入口</p>

      <!-- 服务器地址：留空 = 单机；填了 = C/S 模式连服务端 -->
      <div class="server-box">
        <div class="server-head">
          <span>服务器地址</span>
          <span class="server-mode" :class="'src-' + hubSource">
            {{
              hubSource === 'environment'
                ? '系统环境变量'
                : hubSource === 'config'
                  ? '本机配置'
                  : '单机模式'
            }}
          </span>
        </div>
        <input
          v-model="hubUrl"
          class="server-input"
          type="text"
          placeholder="留空 = 单机模式；如 http://192.168.1.10:8080"
          @input="hubSaved = false"
        />
        <button class="server-save" :disabled="hubSource === 'environment'" @click="saveHubUrl">
          保存
        </button>
        <p v-if="hubSource === 'environment'" class="server-tip">
          当前地址由系统环境变量指定，此处不可改；清除该环境变量后可在此设置。
        </p>
        <p v-else-if="hubMsg" class="server-tip">{{ hubMsg }}</p>
        <p v-else class="server-tip">
          多人共享数据时填服务端地址，重启软件生效；留空则完全离线使用。
        </p>
      </div>

      <!-- 登录 / 注册 分形态：显示名只在注册时出现 -->
      <div class="tabs">
        <button class="tab" :class="{ on: mode === 'login' }" @click="switchTo('login')">
          登录
        </button>
        <button class="tab" :class="{ on: mode === 'register' }" @click="switchTo('register')">
          注册
        </button>
      </div>

      <label class="field">
        <span>用户名</span>
        <input v-model="username" type="text" placeholder="用户名" autocomplete="username" />
      </label>
      <label class="field">
        <span>密码</span>
        <input
          v-model="password"
          type="password"
          placeholder="密码"
          autocomplete="current-password"
        />
      </label>
      <label v-if="mode === 'register'" class="field">
        <span>显示名</span>
        <input v-model="displayName" type="text" placeholder="如：王老师" />
      </label>

      <p v-if="error" class="err">{{ error }}</p>

      <div class="actions">
        <button
          v-if="mode === 'login'"
          class="btn primary"
          :disabled="busy"
          @click="doLogin"
        >
          登录
        </button>
        <template v-else>
          <button class="btn" :disabled="busy" @click="switchTo('login')">已有账号</button>
          <button class="btn primary" :disabled="busy" @click="doRegister">
            {{ busy ? '注册中…' : '注册并登录' }}
          </button>
        </template>
      </div>

      <p class="hint">
        {{
          mode === 'login'
            ? '首次使用请先切到「注册」建账号，之后用同一用户名登录。'
            : '注册成功后自动进入；显示名用于顶栏展示。'
        }}
      </p>
    </div>
  </div>
</template>

<style scoped>
.login-wrap {
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--bg, #0f1115);
}
.card {
  width: 340px;
  padding: 28px 24px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 14px;
  box-shadow: 0 10px 40px rgba(0, 0, 0, 0.25);
}
h1 {
  margin: 0;
  font-size: 20px;
  font-weight: 700;
}
.sub {
  margin: 6px 0 18px;
  color: var(--muted);
  font-size: 12px;
}
.server-box {
  margin-bottom: 18px;
  padding: 12px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--panel-2);
}
.server-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
  font-size: 12px;
  color: var(--muted);
}
.server-mode {
  padding: 2px 8px;
  border-radius: 10px;
  font-size: 11px;
  background: var(--panel);
  border: 1px solid var(--border);
}
.server-mode.src-config {
  color: #4090ff;
  border-color: #4090ff;
}
.server-input {
  width: 100%;
  box-sizing: border-box;
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel);
  color: var(--text);
  font-size: 12px;
}
.server-save {
  margin-top: 8px;
  width: 100%;
  padding: 6px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel);
  color: var(--text);
  cursor: pointer;
  font-size: 12px;
}
.server-save:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.server-tip {
  margin: 8px 0 0;
  font-size: 11px;
  color: var(--muted);
  line-height: 1.5;
}
.tabs {
  display: flex;
  gap: 6px;
  margin-bottom: 18px;
  padding: 4px;
  border-radius: 9px;
  background: var(--panel-2);
  border: 1px solid var(--border);
}
.tab {
  flex: 1;
  padding: 7px 0;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--muted);
  font-size: 13px;
  cursor: pointer;
}
.tab.on {
  background: var(--panel);
  color: var(--text);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.3);
}
.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-bottom: 14px;
  font-size: 13px;
  color: var(--muted);
}
.field input {
  padding: 9px 11px;
  border-radius: 9px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  font-size: 14px;
}
.err {
  color: #e5484d;
  font-size: 13px;
  margin: 0 0 10px;
}
.actions {
  display: flex;
  gap: 10px;
  margin-top: 4px;
}
.btn {
  flex: 1;
  padding: 9px 12px;
  border-radius: 9px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  cursor: pointer;
  font-size: 14px;
}
.btn.primary {
  background: #4090ff;
  border-color: #4090ff;
  color: #fff;
}
.btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.hint {
  margin: 14px 0 0;
  font-size: 11px;
  color: var(--muted);
}
</style>
