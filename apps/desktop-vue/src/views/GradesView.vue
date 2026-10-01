<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import SubmissionCell from '@/components/SubmissionCell.vue'
import { store } from '@/store'
import { createAssignment, importStudents, isTauri } from '@/api'
import {
  editor,
  load,
  save,
  handleKeydown,
  batchMark,
  batchMarkColumn,
  fillDown,
  pasteScores,
  focusCell,
  inSelection,
  selectAll,
} from '@/grid/editor'
import { CORRECTION_VALUES, EXAM_TYPES, STATUS_VALUES } from '@/types'

const dirtyCount = computed(() => Object.keys(editor.dirty).length)
const unsaved = computed(() => dirtyCount.value > 0 || editor.undoStack.length > 0)

// 预警圆点（取该生最高严重度）
const sevOrder: Record<string, number> = { High: 3, Medium: 2, Low: 1 }
function topSeverity(sid: number): string {
  const ws = editor.warnings[sid]
  if (!ws || ws.length === 0) return ''
  let top = ''
  for (const w of ws) {
    if (!top || (sevOrder[w.severity] ?? 0) > sevOrder[top]) top = w.severity
  }
  return top
}
const sevColor: Record<string, string> = {
  High: '#e5484d',
  Medium: '#f5a623',
  Low: '#4aa3ff',
}

const openColMenu = ref<number | null>(null)
function toggleColMenu(ci: number) {
  openColMenu.value = openColMenu.value === ci ? null : ci
}
function markColumn(ci: number, field: 'status' | 'correction' | 'score', value: string, label: string) {
  batchMarkColumn(ci, field, value, label)
  openColMenu.value = null
}
function clearColumnScores(ci: number) {
  batchMarkColumn(ci, 'score', '', '清空本列成绩')
  openColMenu.value = null
}
function fillColumn(ci: number) {
  fillDown(ci)
  openColMenu.value = null
}

// 右键选区菜单
const ctxMenu = ref({ show: false, x: 0, y: 0, row: 0, col: 0 })
function onCtx(e: MouseEvent, row: number, col: number) {
  if (!editor.selection || !inSelection(row, col)) {
    editor.selection = { r1: row, c1: col, r2: row, c2: col }
  }
  focusCell(row, col)
  ctxMenu.value = { show: true, x: e.clientX, y: e.clientY, row, col }
}
function ctxMark(field: 'status' | 'correction' | 'score', value: string) {
  if (editor.selection) batchMark(editor.selection, field, value, '选区标记')
  ctxMenu.value.show = false
}
function ctxClearScores() {
  if (editor.selection) batchMark(editor.selection, 'score', '', '选区清空成绩')
  ctxMenu.value.show = false
}
function ctxPaste() {
  pasteScores()
  ctxMenu.value.show = false
}
function closeMenus() {
  openColMenu.value = null
  ctxMenu.value.show = false
}

function onSave() {
  save()
}

// ── 添加作业 modal ──
const showAddAsg = ref(false)
const asgDate = ref(new Date().toISOString().slice(0, 10))
const asgContent = ref('')
const asgExam = ref(EXAM_TYPES[1].value) // 默认「回家作业」
const addingAsg = ref(false)

function openAddAsg() {
  asgDate.value = new Date().toISOString().slice(0, 10)
  asgContent.value = ''
  asgExam.value = EXAM_TYPES[1].value
  showAddAsg.value = true
}

async function confirmAddAsg() {
  if (!asgContent.value.trim() || store.classId === 0) return
  addingAsg.value = true
  try {
    await createAssignment(store.classId, asgDate.value, asgContent.value.trim(), asgExam.value)
    showAddAsg.value = false
    await load(store.classId) // 刷新列头
  } catch (e) {
    alert('添加作业失败：' + String(e))
  } finally {
    addingAsg.value = false
  }
}

// ── 导入名单（xlsx → base64） ──
const fileInput = ref<HTMLInputElement | null>(null)
const importing = ref(false)
const importMsg = ref('')

function pickFile() {
  fileInput.value?.click()
}

async function onFile(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = '' // 允许重复选同一文件
  if (!file || store.classId === 0) return
  importMsg.value = ''
  importing.value = true
  try {
    const b64 = await fileToBase64(file)
    const report = await importStudents(store.classId, b64)
    importMsg.value = `导入完成：新增 ${report.added}，更新 ${report.updated}，失败 ${report.failed}`
    await load(store.classId) // 刷新学生行
  } catch (err) {
    importMsg.value = '导入失败：' + String(err)
  } finally {
    importing.value = false
  }
}

/** 读取文件为「去掉 data URL 前缀」的纯 base64（Rust 端直接 base64::decode）。 */
function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = reader.result as string
      const comma = result.indexOf(',')
      resolve(comma >= 0 ? result.slice(comma + 1) : result)
    }
    reader.onerror = () => reject(reader.error)
    reader.readAsDataURL(file)
  })
}

onMounted(() => {
  window.addEventListener('keydown', handleKeydown)
  load(store.classId)
})
onUnmounted(() => {
  window.removeEventListener('keydown', handleKeydown)
})
watch(
  () => store.classId,
  (id) => load(id),
)
</script>

<template>
  <section class="grades" @click="closeMenus" @contextmenu.prevent>
    <div class="toolbar">
      <h2>成绩矩阵（可编辑）</h2>
      <label class="expand-toggle">
        <input type="checkbox" v-model="editor.expandAll" />
        全部展开
      </label>
      <button class="btn" @click="selectAll">全选 (Ctrl+A)</button>
      <button class="btn" @click="pasteScores">粘贴成绩</button>
      <button class="btn" @click="openAddAsg">+ 添加作业</button>
      <button class="btn" :disabled="importing" @click="pickFile">
        {{ importing ? '导入中…' : '导入名单' }}
      </button>
      <input
        ref="fileInput"
        type="file"
        accept=".xlsx,.xls"
        style="display: none"
        @change="onFile"
      />
      <span class="spacer" />
      <span v-if="unsaved" class="unsaved">● 未保存 ({{ dirtyCount }})</span>
      <span v-else class="saved">✓ 已同步</span>
      <button class="btn primary" :disabled="editor.saving || !unsaved" @click="onSave">
        {{ editor.saving ? '保存中…' : '保存所有修改' }}
      </button>
    </div>

    <p v-if="editor.error" class="err">{{ editor.error }}</p>
    <p v-if="importMsg" class="imp-msg">{{ importMsg }}</p>
    <p class="tip">
      行=学生，列=每次作业。键盘：方向键移动 · 空格循环状态 · 1-4 设状态 · 字符直填成绩 ·
      Alt+←/→ 切字段 · Enter/F2 编辑 · Ctrl+Z/Y 撤销重做 · Delete 清空 · Esc 取消。
    </p>

    <div class="grid-wrap">
      <vxe-table
        :data="editor.students"
        :loading="editor.loading"
        border
        stripe
        auto-resize
        height="100%"
        :row-config="{ height: 112 }"
        :scroll-y="{ enabled: true, gt: 20, oSize: 6 }"
        :column-config="{ resizable: true }"
      >
        <!-- 学号在最左（它是身份主键、且全班按学号排序），姓名紧跟其后 -->
        <vxe-column field="studentNumber" title="学号" fixed="left" width="130" />

        <vxe-column field="name" title="姓名" fixed="left" width="110">
          <template #default="{ row }">
            <span class="dot" :style="{ background: sevColor[topSeverity(row.id)] || 'transparent' }" />
            <span class="stu-name">{{ row.name }}</span>
          </template>
        </vxe-column>

        <vxe-column
          v-for="(a, ci) in editor.assignments"
          :key="a.id"
          :field="`a${a.id}`"
          :title="`${a.title}（${a.date}）`"
          :min-width="150"
        >
          <template #header>
            <div class="col-head">
              <span class="col-title">{{ a.title }}（{{ a.date }}）</span>
              <button class="col-btn" @click.stop="toggleColMenu(ci)">▾</button>
              <div v-if="openColMenu === ci" class="col-menu" @click.stop>
                <!-- 最高频的一键操作置顶，文案用老师习惯的说法 -->
                <div class="mi primary-mi" @click="markColumn(ci, 'status', '已交', '全部标记为已交')">全部标记为已交</div>
                <div class="mi-sep" />
                <div class="mi" @click="markColumn(ci, 'status', '已交', '全班标记·已交')">全班标记·已交</div>
                <div class="mi" @click="markColumn(ci, 'status', '未交', '全班标记·未交')">全班标记·未交</div>
                <div class="mi" @click="markColumn(ci, 'status', '补交', '全班标记·补交')">全班标记·补交</div>
                <div class="mi" @click="markColumn(ci, 'status', '免做', '全班标记·免做')">全班标记·免做</div>
                <div class="mi" @click="markColumn(ci, 'correction', '已订正', '全班标记·已订正')">全班标记·已订正</div>
                <div class="mi" @click="markColumn(ci, 'correction', '待订正', '全班标记·待订正')">全班标记·待订正</div>
                <div class="mi" @click="clearColumnScores(ci)">清空本列成绩</div>
                <div class="mi" @click="fillColumn(ci)">向下填充</div>
              </div>
            </div>
          </template>
          <template #default="{ row, rowIndex }">
            <SubmissionCell
              :student-id="row.id"
              :assignment-id="a.id"
              :row="rowIndex"
              :col="ci"
              @ctx="onCtx"
            />
          </template>
        </vxe-column>
      </vxe-table>
    </div>

    <!-- 右键选区菜单 -->
    <div
      v-if="ctxMenu.show"
      class="ctx-menu"
      :style="{ left: ctxMenu.x + 'px', top: ctxMenu.y + 'px' }"
      @click.stop
    >
      <div class="mi" v-for="v in STATUS_VALUES" :key="'s' + v" @click="ctxMark('status', v)">
        标记·{{ v }}
      </div>
      <div class="mi" v-for="v in CORRECTION_VALUES" :key="'c' + v" @click="ctxMark('correction', v)">
        订正·{{ v }}
      </div>
      <div class="mi" @click="ctxClearScores">清空成绩</div>
      <div class="mi" @click="ctxPaste">粘贴成绩</div>
    </div>

    <!-- 添加作业 modal -->
    <div v-if="showAddAsg" class="mask" @click.self="showAddAsg = false">
      <div class="dialog">
        <h3>添加作业</h3>
        <label class="lbl">日期</label>
        <input v-model="asgDate" type="date" class="inp" />
        <label class="lbl">作业内容</label>
        <input v-model="asgContent" class="inp" placeholder="如：第 3 课练习" @keyup.enter="confirmAddAsg" />
        <label class="lbl">作业类型</label>
        <select v-model="asgExam" class="inp">
          <option v-for="t in EXAM_TYPES" :key="t.value" :value="t.value">{{ t.label }}</option>
        </select>
        <div class="dlg-actions">
          <button class="btn" :disabled="addingAsg" @click="showAddAsg = false">取消</button>
          <button
            class="btn primary"
            :disabled="addingAsg || !asgContent.trim()"
            @click="confirmAddAsg"
          >
            {{ addingAsg ? '添加中…' : '添加' }}
          </button>
        </div>
      </div>
    </div>

    <p class="mode-note">{{ isTauri ? 'Tauri · 实数据' : '浏览器 · Mock 预览' }}</p>
  </section>
</template>

<style scoped>
.grades {
  height: 100%;
  display: flex;
  flex-direction: column;
}
.toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 8px;
  flex-wrap: wrap;
}
.toolbar h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
}
.expand-toggle {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 13px;
  color: var(--muted);
}
.spacer {
  flex: 1;
}
.btn {
  padding: 6px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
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
.btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.unsaved {
  color: #e5484d;
  font-size: 13px;
}
.saved {
  color: #2fae5f;
  font-size: 13px;
}
.tip {
  margin: 0 0 8px;
  color: var(--muted);
  font-size: 12px;
}
.err {
  color: #e5484d;
  font-size: 13px;
  margin: 0 0 8px;
}
.grid-wrap {
  flex: 1;
  min-height: 0;
}
.dot {
  display: inline-block;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  margin-right: 6px;
  vertical-align: middle;
}
.stu-name {
  font-weight: 600;
}
.col-head {
  position: relative;
  display: flex;
  align-items: center;
  gap: 4px;
}
.col-btn {
  border: none;
  background: transparent;
  cursor: pointer;
  font-size: 12px;
  color: var(--muted);
}
/* 下拉菜单（全班标记 / 右键选区）：暗色主题下用 var(--panel) 会「黑底黑字」看不清，
   统一改成白底黑字，像原生系统菜单一样始终清晰可读。 */
.col-menu,
.ctx-menu {
  position: absolute;
  z-index: 50;
  background: #ffffff;
  border: 1px solid #d8dee6;
  border-radius: 8px;
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
  min-width: 140px;
  padding: 4px;
}
.ctx-menu {
  position: fixed;
}
.mi {
  padding: 6px 10px;
  border-radius: 6px;
  font-size: 13px;
  cursor: pointer;
  white-space: nowrap;
  color: #1f2328;
}
.mi:hover {
  background: #eef1f5;
  color: #1f2328;
}
/* 置顶的「全部标记为已交」给一点强调色，和下面的四态项区分开 */
.primary-mi {
  color: #1f2328;
  font-weight: 600;
}
.primary-mi:hover {
  background: #e3efff;
}
.mi-sep {
  height: 1px;
  margin: 4px 6px;
  background: #e3e6ea;
}
.mode-note {
  margin: 6px 0 0;
  font-size: 11px;
  color: var(--muted);
}
.imp-msg {
  margin: 0 0 8px;
  font-size: 13px;
  color: #2fae5f;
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
  margin: 10px 0 6px;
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
