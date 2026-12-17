<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import {
  editor,
  effective,
  isExpanded,
  inSelection,
  focusCell,
  applyEdit,
  commitEdit,
} from '@/grid/editor'
import type { CellField } from '@/types'

const props = defineProps<{
  studentId: number
  assignmentId: number
  row: number
  col: number
}>()
const emit = defineEmits<{ (e: 'ctx', ev: MouseEvent, row: number, col: number): void }>()

const STATUS_VALUES = ['已交', '未交', '补交', '免做']
const GRADE_VALUES = ['优', '良', '及格', '待及格']
const CORRECTION_VALUES = ['无需订正', '待订正', '已订正', '二次订正']

const expanded = computed(() => isExpanded(props.row, props.col))
const selected = computed(() => inSelection(props.row, props.col))
const isFocused = computed(
  () => editor.focused?.row === props.row && editor.focused?.col === props.col,
)
const editingField = computed<CellField | null>(() =>
  editor.mode.kind === 'editing' && isFocused.value ? editor.mode.field : null,
)
const eff = computed(() => effective(props.studentId, props.assignmentId))

const summary = computed(() => {
  const e = eff.value
  return [e.status, e.score || '—', e.grade || '—', e.correction].join(' · ')
})

// 成绩框本地缓冲（仅编辑时编辑，避免每次击键压 undo 栈）
const buffer = ref('')
const scoreRef = ref<HTMLInputElement | null>(null)
const statusRef = ref<HTMLSelectElement | null>(null)
const gradeRef = ref<HTMLSelectElement | null>(null)
const correctionRef = ref<HTMLSelectElement | null>(null)

function fieldRef(f: CellField): HTMLInputElement | HTMLSelectElement | null {
  if (f === 'score') return scoreRef.value
  if (f === 'status') return statusRef.value
  if (f === 'grade') return gradeRef.value
  return correctionRef.value
}

// 进入编辑态时聚焦对应控件，并消费键盘 seed
watch(editingField, (f) => {
  if (!isFocused.value || !f) return
  nextTick(() => {
    const el = fieldRef(f)
    el?.focus()
    if (f === 'score') {
      if (editor.pendingSeed != null) {
        buffer.value = editor.pendingSeed
        editor.pendingSeed = null
      } else {
        buffer.value = eff.value.score
      }
    }
  })
})

function onScoreFocus() {
  if (editor.mode.kind !== 'editing' || editingField.value !== 'score') {
    focusCell(props.row, props.col, { editing: 'score' })
  }
}
function onScoreInput(e: Event) {
  buffer.value = (e.target as HTMLInputElement).value
}
function onScoreCommit() {
  commitEdit(props.studentId, props.assignmentId, 'score', buffer.value)
}
function onSelectFocus(f: CellField) {
  if (editor.mode.kind !== 'editing' || editingField.value !== f) {
    focusCell(props.row, props.col, { editing: f })
  }
}
function onSelectChange(f: CellField, e: Event) {
  applyEdit(props.studentId, props.assignmentId, f, (e.target as HTMLSelectElement).value)
}

function onClickCell() {
  focusCell(props.row, props.col)
}
function onContext(e: MouseEvent) {
  emit('ctx', e, props.row, props.col)
}
</script>

<template>
  <div
    class="cell"
    :class="{ expanded, selected, focused: isFocused }"
    @click="onClickCell"
    @contextmenu="onContext"
  >
    <!-- 非展开：紧凑单行摘要（12pt，可扫读） -->
    <div v-if="!expanded" class="summary">{{ summary }}</div>

    <!-- 展开：竖排四行，各占一行，13pt，左标签 60px 右对齐 -->
    <div v-else class="vertical">
      <div class="row" :class="{ active: editingField === 'status' }">
        <span class="lbl">提交状态</span>
        <select
          ref="statusRef"
          class="ctl"
          data-field="status"
          :value="eff.status"
          @focus="onSelectFocus('status')"
          @change="onSelectChange('status', $event)"
        >
          <option v-for="v in STATUS_VALUES" :key="v" :value="v">{{ v }}</option>
        </select>
      </div>
      <div class="row" :class="{ active: editingField === 'score' }">
        <span class="lbl">成绩</span>
        <input
          ref="scoreRef"
          class="ctl"
          data-field="score"
          type="text"
          :value="editingField === 'score' ? buffer : eff.score"
          @focus="onScoreFocus"
          @input="onScoreInput"
          @change="onScoreCommit"
          @blur="onScoreCommit"
          @keydown.enter.prevent="onScoreCommit"
          @keydown.tab.prevent="onScoreCommit"
        />
      </div>
      <div class="row" :class="{ active: editingField === 'grade' }">
        <span class="lbl">等第</span>
        <select
          ref="gradeRef"
          class="ctl"
          data-field="grade"
          :value="eff.grade"
          @focus="onSelectFocus('grade')"
          @change="onSelectChange('grade', $event)"
        >
          <option value="">—</option>
          <option v-for="v in GRADE_VALUES" :key="v" :value="v">{{ v }}</option>
        </select>
      </div>
      <div class="row" :class="{ active: editingField === 'correction' }">
        <span class="lbl">订正状态</span>
        <select
          ref="correctionRef"
          class="ctl"
          data-field="correction"
          :value="eff.correction"
          @focus="onSelectFocus('correction')"
          @change="onSelectChange('correction', $event)"
        >
          <option v-for="v in CORRECTION_VALUES" :key="v" :value="v">{{ v }}</option>
        </select>
      </div>
    </div>
  </div>
</template>

<style scoped>
.cell {
  height: 100%;
  box-sizing: border-box;
  padding: 2px 4px;
  cursor: cell;
  border: 1px solid transparent;
}
.cell.selected {
  background: rgba(64, 128, 255, 0.12);
}
.cell.focused {
  border-color: #4090ff;
  /* 不再铺满整格蓝底（视觉上是个大蓝框）→ 焦点靠蓝边框 + 收缩的 .row.active 高亮表达 */
  background: transparent;
}
.summary {
  font-size: 12pt;
  line-height: 20px;
  color: #333;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
/* width:max-content → 内容块贴合「标签+控件」实际宽度，不再被拉成整格宽；
   顺带避免 4 字标签（提交状态/订正状态）在窄格里被挤成两行。 */
.vertical {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  padding: 2px 0;
  width: max-content;
  max-width: 100%;
}
.row {
  display: flex;
  align-items: center;
  min-height: 24px;
  width: max-content;
  max-width: 100%;
  border-radius: 4px;
  box-sizing: border-box;
}
.row.active {
  background: rgba(64, 144, 255, 0.22);
}
.lbl {
  width: 60px;
  flex: 0 0 60px;
  text-align: right;
  padding-right: 6px;
  font-size: 12pt;
  color: #888;
}
/* 控件按内容自适应，不再 flex:1 撑满整格（否则展开态下拉/输入框拉成整行黑条）。
   select 用 width:auto 取「最长选项」宽度；文本框默认约 20 字符太宽，单独压到 72px。 */
.ctl {
  flex: 0 0 auto;
  width: auto;
  max-width: 100%;
  font-size: 13pt;
  min-width: 0;
  box-sizing: border-box;
}
input.ctl {
  width: 72px;
}
</style>
