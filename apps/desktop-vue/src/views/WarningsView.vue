<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ackWarning, getWarnings, listStudents } from '@/api'
import { store } from '@/store'
import { SUBJECTS, type StudentDto, type WarningDto } from '@/types'

const warnings = ref<WarningDto[]>([])
const students = ref<StudentDto[]>([])
const loading = ref(false)
/** 上次成功刷新的时间，给「刷新」按钮旁的反馈（少读字：一行日期时间）。 */
const lastLoadedAt = ref('')
/** 学科筛选：空串 = 全部学科（后端逐科各算一遍）；选中则只算/只看那一科。 */
const subject = ref('')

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
      getWarnings(store.classId, subject.value || undefined),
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

// ── 确认预警（本机确认：Open → Acknowledged，圆点变绿但留痕） ──
const acking = ref('')
async function onAck(w: WarningDto) {
  acking.value = w.warningId
  try {
    await ackWarning(w.warningId)
    await load()
  } finally {
    acking.value = ''
  }
}
</script>

<template>
  <section>
    <div class="head">
      <h2>预警（只读）</h2>
      <select v-model="subject" class="subject" :disabled="loading" title="按学科筛选预警（语数外容差不同）">
        <option value="">全部学科</option>
        <option v-for="s in SUBJECTS" :key="s" :value="s">{{ s }}</option>
      </select>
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
      <vxe-column field="status" title="状态" width="120">
        <template #default="{ row }">
          <span :class="row.status === 'Open' ? 'st-open' : 'st-ack'">
            {{ row.status === 'Open' ? '待处理' : '已确认' }}
          </span>
        </template>
      </vxe-column>
      <vxe-column title="" width="90">
        <template #default="{ row }">
          <button
            v-if="row.status === 'Open'"
            class="ack-btn"
            :disabled="acking === row.warningId"
            @click="onAck(row)"
          >
            {{ acking === row.warningId ? '…' : '确认' }}
          </button>
        </template>
      </vxe-column>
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
.subject {
  padding: 5px 8px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  font-size: 13px;
  cursor: pointer;
}
.subject:disabled {
  opacity: 0.5;
  cursor: not-allowed;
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
.st-open {
  color: var(--level-urgent);
  font-weight: 600;
}
.st-ack {
  color: var(--ok);
}
.ack-btn {
  padding: 2px 10px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  cursor: pointer;
  font-size: 12px;
}
.ack-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}
.ack-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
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
