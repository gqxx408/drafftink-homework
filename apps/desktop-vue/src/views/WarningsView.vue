<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { getWarnings, listStudents } from '@/api'
import { store } from '@/store'
import type { StudentDto, WarningDto } from '@/types'

const warnings = ref<WarningDto[]>([])
const students = ref<StudentDto[]>([])
const loading = ref(false)
/** 上次成功刷新的时间，给「刷新」按钮旁的反馈（少读字：一行日期时间）。 */
const lastLoadedAt = ref('')

const nameOf = (sid: number) =>
  students.value.find((s) => s.id === sid)?.name ?? `#${sid}`

const rows = computed(() =>
  warnings.value.map((w) => ({ ...w, studentName: nameOf(w.studentId) })),
)

async function load() {
  if (store.classId === 0) return
  loading.value = true
  try {
    const [w, st] = await Promise.all([
      getWarnings(store.classId),
      listStudents(store.classId),
    ])
    warnings.value = w
    students.value = st
    const d = new Date()
    lastLoadedAt.value = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}:${String(d.getSeconds()).padStart(2, '0')}`
  } finally {
    loading.value = false
  }
}

onMounted(load)
watch(() => store.classId, load)
</script>

<template>
  <section>
    <div class="head">
      <h2>预警（只读）</h2>
      <button class="refresh" :disabled="loading || store.classId === 0" @click="load">
        {{ loading ? '刷新中…' : '⟳ 刷新预警' }}
      </button>
      <span v-if="lastLoadedAt" class="loaded-at">上次刷新 {{ lastLoadedAt }}</span>
    </div>
    <vxe-table :data="rows" :loading="loading" border stripe auto-resize height="100%">
      <vxe-column field="studentName" title="学生" width="140" />
      <vxe-column field="severity" title="级别" width="100">
        <template #default="{ row }">
          <span class="sev" :class="'sev-' + String(row.severity).toLowerCase()">
            {{ row.severity }}
          </span>
        </template>
      </vxe-column>
      <vxe-column field="reason" title="原因" min-width="240" />
      <vxe-column field="status" title="状态" width="120" />
      <vxe-column field="createdAt" title="创建时间" width="200" />
    </vxe-table>
  </section>
</template>

<style scoped>
section {
  height: 100%;
}
h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
}
.head {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 12px;
}
.refresh {
  padding: 5px 14px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  cursor: pointer;
  font-size: 13px;
}
.refresh:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}
.refresh:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.loaded-at {
  color: var(--muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.sev {
  font-weight: 600;
}
.sev-high {
  color: var(--danger);
}
.sev-medium {
  color: var(--warn);
}
.sev-low {
  color: var(--ok);
}
</style>
