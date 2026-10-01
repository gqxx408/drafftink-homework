<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { listClasses } from '@/api'
import { store } from '@/store'

const loading = ref(false)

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
</script>

<template>
  <label class="class-select">
    <span class="lbl">班级</span>
    <select
      class="sel"
      :value="store.classId"
      @change="store.classId = Number(($event.target as HTMLSelectElement).value)"
    >
      <option v-for="c in store.classes" :key="c.id" :value="c.id">
        {{ c.name }}
      </option>
      <option v-if="store.classes.length === 0" :value="0">（无班级）</option>
    </select>
    <span v-if="loading" class="hint">加载中…</span>
  </label>
</template>

<style scoped>
.class-select {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}
.lbl {
  color: var(--muted);
}
.sel {
  background: var(--panel-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 6px 10px;
}
.hint {
  color: var(--muted);
  font-size: 12px;
}
</style>
