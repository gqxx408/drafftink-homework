<script setup lang="ts">
// 启动更新提示：显示 Gitee release 的版本/时间/说明，提供「下载安装包」与「稍后」。
// 只负责交互；检测与下载都走 Rust 命令（见 api/tauri.ts）。
import { ref } from 'vue'
import type { AppUpdateInfo } from '@/types'
import { downloadAppUpdate, revealPath } from '@/api'

const props = defineProps<{ info: AppUpdateInfo }>()
const emit = defineEmits<{ (e: 'close'): void }>()

const downloading = ref(false)
const message = ref('')
const downloadedPath = ref('')

async function doDownload() {
  if (!props.info.assetUrl) {
    // Gitee release 只有外壳、附件还没由国内本机补挂时，引导去 release 页手动下。
    openReleasePage()
    message.value = '该版本的安装包还没同步到 Gitee，已打开 Release 页面，请从中下载（或稍后再试）。'
    return
  }
  downloading.value = true
  message.value = '正在下载…'
  try {
    const path = await downloadAppUpdate(props.info.assetName, props.info.assetUrl)
    downloadedPath.value = path
    message.value = `已下载到：${path}。请关闭软件后双击安装。`
  } catch (e) {
    message.value = `下载失败：${(e as Error).message}`
  } finally {
    downloading.value = false
  }
}

function openReleasePage() {
  if (props.info.releaseUrl) window.open(props.info.releaseUrl, '_blank')
}
</script>

<template>
  <div class="update-mask" @click.self="emit('close')">
    <div class="update-dialog">
      <div class="update-head">
        <h2>发现新版本</h2>
        <button class="close-btn" @click="emit('close')" aria-label="关闭">×</button>
      </div>
      <div class="update-body">
        <div class="update-version">{{ info.tag }}</div>
        <div class="update-date">发布于 {{ info.publishedAt.slice(0, 19).replace('T', ' ') }}</div>
        <div v-if="info.body" class="update-notes">{{ info.body }}</div>
        <div v-else class="update-notes muted">（本次更新没有填写说明）</div>

        <div v-if="message" class="update-message">{{ message }}</div>
        <div v-if="downloadedPath" class="update-path-row">
          <button class="link-btn" @click="revealPath(downloadedPath)">打开所在文件夹 ›</button>
        </div>
      </div>
      <div class="update-actions">
        <button class="link-btn release-link" @click="openReleasePage">打开 Release 页 ›</button>
        <span class="spacer" />
        <button class="btn" @click="emit('close')">稍后</button>
        <button class="btn btn-primary" :disabled="downloading" @click="doDownload">
          {{ downloading ? '下载中…' : '下载安装包' }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.update-mask {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.55);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 1000;
}
.update-dialog {
  width: 480px;
  max-width: 92vw;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
  overflow: hidden;
}
.update-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 16px 20px;
  border-bottom: 1px solid var(--border);
}
.update-head h2 {
  margin: 0;
  font-size: 16px;
}
.close-btn {
  border: none;
  background: transparent;
  color: var(--muted);
  font-size: 22px;
  line-height: 1;
  cursor: pointer;
}
.update-body {
  padding: 18px 20px;
}
.update-version {
  font-size: 20px;
  font-weight: 700;
  color: var(--level-ok);
}
.update-date {
  font-size: 12px;
  color: var(--muted);
  margin-top: 4px;
}
.update-notes {
  margin-top: 12px;
  font-size: 13px;
  line-height: 1.6;
  white-space: pre-wrap;
  max-height: 160px;
  overflow-y: auto;
}
.update-notes.muted {
  color: var(--muted);
}
.update-message {
  margin-top: 14px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--panel-2);
  font-size: 12px;
  line-height: 1.5;
  word-break: break-all;
}
.update-path-row {
  margin-top: 8px;
}
.link-btn {
  border: none;
  background: transparent;
  color: #4090ff;
  cursor: pointer;
  font-size: 12px;
  padding: 0;
}
.update-actions {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 10px;
  padding: 14px 20px;
  border-top: 1px solid var(--border);
}
.update-actions .spacer {
  flex: 1;
}
.release-link {
  margin-right: auto;
}
.btn {
  padding: 7px 16px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  cursor: pointer;
  font-size: 13px;
}
.btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}
.btn-primary {
  background: #4090ff;
  border-color: #4090ff;
  color: #fff;
}
</style>
