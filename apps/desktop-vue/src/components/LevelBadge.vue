<script setup lang="ts">
// 掌握度/预警徽章：色 + 图标 + 文字三合一（UI 规范 3.1，禁裸色点）。
// level 取值与后端分级对齐：已掌握 / 不稳定 / 未掌握（也兼容预警的紧急/预警/关注/已处理）。
import { computed } from 'vue'

const props = defineProps<{ level: string }>()

const MAP: Record<string, { var: string; icon: string }> = {
  已掌握: { var: 'var(--level-ok)', icon: '✓' },
  已处理: { var: 'var(--level-ok)', icon: '✓' },
  不稳定: { var: 'var(--level-warn)', icon: '▲' },
  预警: { var: 'var(--level-warn)', icon: '▲' },
  未掌握: { var: 'var(--level-urgent)', icon: '⚠' },
  紧急: { var: 'var(--level-urgent)', icon: '⚠' },
  关注: { var: 'var(--level-watch)', icon: '●' },
}

const style = computed(() => MAP[props.level] ?? { var: 'var(--muted)', icon: '·' })
</script>

<template>
  <span class="level-badge" :style="{ color: style.var, borderColor: style.var }">
    <span class="icon">{{ style.icon }}</span>{{ level }}
  </span>
</template>

<style scoped>
.level-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 1px 8px;
  border: 1px solid;
  border-radius: 999px;
  font-size: 12px;
  line-height: 18px;
  white-space: nowrap;
}
.icon {
  font-size: 11px;
}
</style>
