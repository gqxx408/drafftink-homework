<script setup lang="ts">
// 班级选择器（页面头部的班级上下文）。在「只选」之外补上「＋ 新建班级…」——
// 选它即弹命名框 → createClass → 刷新并自动选中新班，当前页经 store.classId 监听自动重载。
import { onMounted, ref } from 'vue'
import { listClasses, createClass } from '@/api'
import { store } from '@/store'

const loading = ref(false)
const showCreate = ref(false)
const newName = ref('')
const creating = ref(false)

const NEW = '__new__'

async function load() {
  loading.value = true
  try {
    const classes = await listClasses()
    store.classes = classes
    if (store.classId === 0 && classes.length > 0) {
      store.classId = classes[0].id
    }
  } finally {
    loading.value = false
  }
}
onMounted(load)

function onChange(e: Event) {
  const v = (e.target as HTMLSelectElement).value
  if (v === NEW) {
    newName.value = ''
    showCreate.value = true
    return // 不改变当前选中（弹窗取消时维持原班级）
  }
  store.classId = Number(v)
}

async function confirmCreate() {
  const name = newName.value.trim()
  if (!name) return
  creating.value = true
  try {
    const id = await createClass(name)
    store.classes = await listClasses()
    store.classId = id // 新建后自动选中
    showCreate.value = false
  } catch (err) {
    alert('新建班级失败：' + String(err))
  } finally {
    creating.value = false
  }
}
</script>

<template>
  <label class="class-select">
    <span class="lbl">班级</span>
    <select class="sel" :value="store.classId" @change="onChange">
      <option v-if="store.classes.length === 0" :value="0">（无班级）</option>
      <option v-for="c in store.classes" :key="c.id" :value="c.id">
        {{ c.name }}
      </option>
      <option disabled>──────────</option>
      <option :value="NEW">＋ 新建班级…</option>
    </select>
    <span v-if="loading" class="hint">加载中…</span>
  </label>

  <!-- 新建班级对话框 -->
  <div v-if="showCreate" class="cs-mask" @click.self="showCreate = false">
    <div class="cs-dialog">
      <h3>新建班级</h3>
      <input
        v-model="newName"
        class="cs-inp"
        placeholder="如：高一(4)班"
        @keyup.enter="confirmCreate"
      />
      <div class="cs-actions">
        <button class="cs-btn" @click="showCreate = false">取消</button>
        <button class="cs-btn primary" :disabled="creating || !newName.trim()" @click="confirmCreate">
          {{ creating ? '创建中…' : '创建' }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.class-select {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}
.lbl {
  color: var(--muted);
  font-size: 13px;
}
.sel {
  background: var(--panel-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 6px 10px;
  font-size: 13px;
  font-family: inherit;
  max-width: 180px;
}
.hint {
  color: var(--muted);
  font-size: 12px;
}

.cs-mask {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.5);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 60;
}
.cs-dialog {
  width: 340px;
  max-width: 92vw;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 20px;
}
.cs-dialog h3 {
  margin: 0 0 14px;
  font-size: 15px;
  font-weight: 600;
}
.cs-inp {
  width: 100%;
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  font-size: 14px;
  font-family: inherit;
  box-sizing: border-box;
}
.cs-inp:focus {
  outline: none;
  border-color: var(--accent);
}
.cs-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 16px;
}
.cs-btn {
  height: 32px;
  padding: 0 14px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  font-size: 13px;
  cursor: pointer;
  font-family: inherit;
}
.cs-btn.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: #fff;
}
.cs-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
