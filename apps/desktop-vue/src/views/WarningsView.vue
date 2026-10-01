<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { getWarnings, listStudents } from '@/api'
import { store } from '@/store'
import type { StudentDto, WarningDto } from '@/types'

const warnings = ref<WarningDto[]>([])
const students = ref<StudentDto[]>([])
const loading = ref(false)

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
  } finally {
    loading.value = false
  }
}

onMounted(load)
watch(() => store.classId, load)
</script>

<template>
  <section>
    <h2>预警（只读）</h2>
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
  margin: 0 0 12px;
  font-size: 16px;
  font-weight: 600;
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
