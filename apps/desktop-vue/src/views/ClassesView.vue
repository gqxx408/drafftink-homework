<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { createClass, deleteClass, listClasses } from '@/api'
import { store } from '@/store'
import type { ClassDto } from '@/types'

const rows = ref<ClassDto[]>([])
const loading = ref(false)

// 新建班级 modal
const showCreate = ref(false)
const newName = ref('')
const creating = ref(false)

async function load() {
  loading.value = true
  try {
    const classes = await listClasses()
    rows.value = classes
    store.classes = classes
    if (store.classId === 0 && classes.length > 0) {
      store.classId = classes[0].id
    }
  } finally {
    loading.value = false
  }
}

function openCreate() {
  newName.value = ''
  showCreate.value = true
}

async function confirmCreate() {
  const name = newName.value.trim()
  if (!name) return
  creating.value = true
  try {
    const id = await createClass(name)
    showCreate.value = false
    await load()
    store.classId = id // 新建后自动选中
  } catch (e) {
    alert('新建班级失败：' + String(e))
  } finally {
    creating.value = false
  }
}

async function removeRow(c: ClassDto) {
  if (!confirm(`确认删除班级「${c.name}」？其学生/作业/成绩将一并删除。`)) return
  try {
    await deleteClass(c.id)
    if (store.classId === c.id) store.classId = 0
    await load()
  } catch (e) {
    alert('删除失败：' + String(e))
  }
}

onMounted(load)
</script>

<template>
  <section>
    <div class="head">
      <h2>班级管理</h2>
      <button class="btn primary" @click="openCreate">+ 新建班级</button>
    </div>

    <vxe-table :data="rows" :loading="loading" border stripe auto-resize height="100%">
      <vxe-column type="seq" width="60" title="#" />
      <vxe-column field="id" title="ID" width="100" />
      <vxe-column field="name" title="班级名称" min-width="200" />
      <vxe-column title="操作" width="120">
        <template #default="{ row }">
          <button class="btn danger" @click="removeRow(row)">删除</button>
        </template>
      </vxe-column>
    </vxe-table>

    <!-- 新建班级 modal -->
    <div v-if="showCreate" class="mask" @click.self="showCreate = false">
      <div class="dialog">
        <h3>新建班级</h3>
        <label class="lbl">班级名称</label>
        <input v-model="newName" class="inp" placeholder="如：高一(4)班" @keyup.enter="confirmCreate" />
        <div class="dlg-actions">
          <button class="btn" :disabled="creating" @click="showCreate = false">取消</button>
          <button class="btn primary" :disabled="creating || !newName.trim()" @click="confirmCreate">
            {{ creating ? '创建中…' : '创建' }}
          </button>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
section {
  height: 100%;
  display: flex;
  flex-direction: column;
}
.head {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 12px;
}
h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
}
.btn {
  padding: 6px 12px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  cursor: pointer;
  font-size: 13px;
}
.btn.primary {
  background: #4090ff;
  border-color: #4090ff;
  color: #fff;
}
.btn.danger {
  background: rgba(229, 72, 77, 0.12);
  border-color: rgba(229, 72, 77, 0.4);
  color: #e5484d;
}
.btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.mask {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 100;
}
.dialog {
  width: 320px;
  padding: 20px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
}
.dialog h3 {
  margin: 0 0 12px;
  font-size: 15px;
}
.lbl {
  display: block;
  font-size: 12px;
  color: var(--muted);
  margin-bottom: 6px;
}
.inp {
  width: 100%;
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  font-size: 14px;
  box-sizing: border-box;
}
.dlg-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 16px;
}
</style>
