<script setup lang="ts">
// 错因标签：颜色 + 汉字 + 说明三合一（UI 规范 3.1「颜色永远带文字」）。
// 色值只引用 --cause-* 语义变量，组件内禁止硬编码。
import { computed } from 'vue'
import { CAUSE_COLOR, toErrorCause } from '@/types'

const props = defineProps<{ cause: string; short?: boolean }>()

const v = computed(() => toErrorCause(props.cause))
const text = computed(() => (props.short ? { concept: '概', compute: '算', read: '审', careless: '粗' }[v.value] : { concept: '概念不懂', compute: '计算失误', read: '审题偏差', careless: '粗心' }[v.value]))
</script>

<template>
  <span class="cause-tag" :style="{ color: CAUSE_COLOR[v], borderColor: CAUSE_COLOR[v] }">
    {{ text }}
  </span>
</template>

<style scoped>
.cause-tag {
  display: inline-block;
  padding: 1px 8px;
  border: 1px solid;
  border-radius: 999px;
  font-size: 12px;
  line-height: 18px;
  white-space: nowrap;
  background: transparent;
}
</style>
