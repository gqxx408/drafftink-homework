<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import SubmissionCell from '@/components/SubmissionCell.vue'
import { store } from '@/store'
import {
  createAssignment,
  exportGradesXlsx,
  exportGradesOds,
  exportSemesterPdf,
  getCorrectionSummary,
  getTeacherComment,
  importStudentsFile,
  isTauri,
  revealPath,
  saveTeacherComment,
} from '@/api'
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
import type { CorrectionRowDto } from '@/types'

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

// 列头下拉菜单（全班标记等）。
// 必须 Teleport 到 body：vxe-table 的表头容器是 `.vxe-table--header-wrapper{overflow:hidden}`，
// 菜单原先作为表头单元格的绝对定位子元素，往下展开就会被这条 overflow 裁掉（只剩顶端一条），
// 而且会被 fixed="left" 的固定列压在下面。改成 body 上的 fixed 浮层 + 按按钮位置定位后，
// 既不被裁切也不受表格层叠影响。
const openColMenu = ref<number | null>(null)
const colMenuPos = ref({ x: 0, y: 0, maxH: 500 })
// 菜单宽度用于右对齐；高度不再写死做翻边判断——菜单一律向下展开，
// 下方空间不够时靠 maxH 让菜单自己滚，避免翻到视口顶部被顶栏盖住。
const COL_MENU_W = 172
const MENU_PAD = 8

// 用 data 属性而不是函数 ref：表头单元格会被 vxe 重渲染，querySelector 在 nextTick 后一定拿得到
function colBtnEl(ci: number): HTMLElement | null {
  return document.querySelector<HTMLElement>(`.col-btn[data-col-btn="${ci}"]`)
}

function placeColMenu() {
  const ci = openColMenu.value
  if (ci === null) return
  const btn = colBtnEl(ci)
  if (!btn) return
  const r = btn.getBoundingClientRect()
  // 右对齐到按钮右侧；贴右边界时先退回按钮左侧，再夹进视口，保证整体可见
  let x = r.right - COL_MENU_W
  if (x < MENU_PAD) x = r.left
  if (x + COL_MENU_W > window.innerWidth - MENU_PAD) {
    x = Math.max(MENU_PAD, window.innerWidth - MENU_PAD - COL_MENU_W)
  }
  // 一律在按钮下方展开。之前有「下方放不下就翻到上方」的逻辑，
  // 但列头贴近视口顶部时翻上去会被顶部工具栏盖住（只露出中间几项）——
  // 老师要的是展开项完整可见，所以改为固定向下，不够高就菜单内滚动。
  const y = r.bottom + 4
  const maxH = Math.max(120, window.innerHeight - y - MENU_PAD)
  colMenuPos.value = { x, y, maxH }
}

async function toggleColMenu(ci: number) {
  if (openColMenu.value === ci) {
    openColMenu.value = null
    return
  }
  openColMenu.value = ci
  await nextTick()
  placeColMenu()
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
  openColMenu.value = null // 弹窗要盖在浮层菜单之上，顺手收起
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

// ── 导入名单：Tauri 弹原生「打开文件」对话框选 xlsx，Rust 侧读盘解析 ──
// 不再用 <input type="file"> + FileReader：同一屏里一个是网页框、一个是原生框，
// 观感和取消语义都不统一（2026-10-02 与导出 Excel / 导出 PDF 一并统一）。
const importing = ref(false)
const importMsg = ref('')

/** 导入名单；取消时返回 null，此时一行数据都没动。 */
async function onImport() {
  if (!isTauri) return
  importMsg.value = ''
  importing.value = true
  try {
    const report = await importStudentsFile(store.classId)
    if (!report) {
      importMsg.value = '已取消导入'
      return
    }
    importMsg.value = `导入完成：新增 ${report.added}，更新 ${report.updated}，失败 ${report.failed}`
    await load(store.classId) // 刷新学生行
  } catch (err) {
    importMsg.value = '导入失败：' + String(err)
  } finally {
    importing.value = false
  }
}

// ── 导出 Excel：同样弹原生「另存为」，老师自选位置；取消 = 不落盘 ──
const exporting = ref(false)
const exportMsg = ref('')
/** 已保存的 Excel 路径；非空时提示行可点击「打开所在文件夹」。 */
const xlsxSavedPath = ref('')

async function onExport() {
  if (!isTauri) return
  exporting.value = true
  exportMsg.value = ''
  xlsxSavedPath.value = ''
  try {
    const p = await exportGradesXlsx(store.classId)
    if (p) {
      exportMsg.value = `Excel 已保存：${p}`
      xlsxSavedPath.value = p
    } else {
      exportMsg.value = '已取消导出'
    }
  } catch (e) {
    exportMsg.value = `导出失败：${e}`
  } finally {
    exporting.value = false
  }
}

/** 在资源管理器里打开已保存的 Excel 所在目录（路径可能很长，别让老师自己找）。 */
async function onRevealXlsx() {
  if (!xlsxSavedPath.value) return
  try {
    await revealPath(xlsxSavedPath.value)
  } catch (e) {
    exportMsg.value = `打不开所在目录：${e}`
  }
}

// ── 导出 ODS：十年归档用开放格式，与 Excel 共用同一份成绩矩阵 ──
// 独立 loading 态：两种导出各有自己的对话框，共用一个标志会让按钮一起转圈。
const odsExporting = ref(false)
const odsMsg = ref('')
const odsSavedPath = ref('')

async function onExportOds() {
  if (!isTauri) return
  odsExporting.value = true
  odsMsg.value = ''
  odsSavedPath.value = ''
  try {
    const p = await exportGradesOds(store.classId)
    if (p) {
      odsMsg.value = `ODS 已保存：${p}`
      odsSavedPath.value = p
    } else {
      odsMsg.value = '已取消导出'
    }
  } catch (e) {
    odsMsg.value = `ODS 导出失败：${e}`
  } finally {
    odsExporting.value = false
  }
}

async function onRevealOds() {
  if (!odsSavedPath.value) return
  try {
    await revealPath(odsSavedPath.value)
  } catch (e) {
    odsMsg.value = `打不开所在目录：${e}`
  }
}

// ── 学期总评 PDF 导出（整班一份多页）──
// 独立 loading 态：PDF 渲染比 xlsx 慢（要排版 + 嵌中文字体），
// 不复用 exporting，否则两个按钮会一起转圈、看不出在等哪个。
const pdfExporting = ref(false)
// 已导出的文件路径；非空时提示行可点击「打开所在文件夹」。
const pdfMsg = ref('')
const pdfSavedPath = ref('')

async function onExportPdf() {
  if (!isTauri) return
  // 有未保存改动时先拦住：报告会读数据库里的分数，
  // 拿未保存的脏矩阵去导出，报告上的数字会和界面上看到的不一致。
  if (unsaved.value) {
    pdfMsg.value = '有未保存的修改，请先保存再导出总评'
    pdfSavedPath.value = ''
    return
  }
  pdfExporting.value = true
  pdfMsg.value = ''
  pdfSavedPath.value = ''
  try {
    // 后端弹原生「另存为」对话框，用户自选位置；取消时返回 null
    const p = await exportSemesterPdf(store.classId)
    if (p) {
      pdfMsg.value = `总评已保存：${p}`
      pdfSavedPath.value = p
    } else {
      pdfMsg.value = '已取消导出'
    }
  } catch (e) {
    pdfMsg.value = `总评导出失败：${e}`
    pdfSavedPath.value = ''
  } finally {
    pdfExporting.value = false
  }
}

async function onRevealPdf() {
  if (!pdfSavedPath.value) return
  try {
    await revealPath(pdfSavedPath.value)
  } catch (e) {
    pdfMsg.value = `打不开所在目录：${e}`
  }
}

// ── 订正追踪面板：每作业一行进度条（待订正/已订正/二次订正） ──
const corrOpen = ref(false)
const corrRows = ref<CorrectionRowDto[]>([])
const corrLoading = ref(false)

async function toggleCorr() {
  corrOpen.value = !corrOpen.value
  if (!corrOpen.value) return
  corrLoading.value = true
  try {
    corrRows.value = await getCorrectionSummary(store.classId)
  } finally {
    corrLoading.value = false
  }
}

const corrPct = (r: CorrectionRowDto) =>
  r.total === 0 ? 0 : Math.round((r.done / r.total) * 100)

// ── 学期评语（教师寄语）：点某个学生单独写，不做整班批量面板 ──
// 理由很直接：评语是给「这一个孩子」说的话，批量框里写着写着就成模板话，
// 家长一眼看穿；一次一个学生，写的人和读的人才对得上（2026-10-03 产品确认）。
const COMMENT_MAX_LEN = 300 // 与后端 facade::MAX_COMMENT_LEN 一致
const cmtOpen = ref(false)
const cmtSaving = ref(false)
const cmtMsg = ref('')
const cmtStudentId = ref<number | null>(null)
const cmtText = ref('')
/** 学期名由 Rust 侧回传（与总评 PDF 同一口径），前端不自己拼字符串。 */
const cmtSemester = ref('')

async function openComment(studentId: number) {
  cmtStudentId.value = studentId
  cmtMsg.value = ''
  cmtText.value = ''
  cmtSemester.value = ''
  try {
    const c = await getTeacherComment(store.classId, studentId)
    if (c) {
      cmtText.value = c.text
      cmtSemester.value = c.semester
    }
  } catch (e) {
    cmtMsg.value = '读评语失败：' + String(e)
  }
}

/** 切换学生：重新拉他那一段，避免把上一个孩子的评语写到这孩子名下。 */
function onPickStudent(e: Event) {
  const id = Number((e.target as HTMLSelectElement).value)
  if (id) void openComment(id)
}

function toggleComment() {
  cmtOpen.value = !cmtOpen.value
  if (!cmtOpen.value) return
  if (cmtStudentId.value !== null) return
  const first = editor.students[0]
  if (first) void openComment(first.id)
  else cmtMsg.value = '该班还没有学生'
}

async function saveComment() {
  if (cmtStudentId.value === null || !store.classId) return
  cmtSaving.value = true
  cmtMsg.value = ''
  try {
    await saveTeacherComment(store.classId, cmtStudentId.value, cmtText.value)
    cmtMsg.value = cmtText.value.trim()
      ? '已保存，导出总评时会印在这个孩子的「教师寄语」栏'
      : '已清空该生评语，总评里这一栏会整块省略'
  } catch (e) {
    cmtMsg.value = '保存失败：' + String(e)
  } finally {
    cmtSaving.value = false
  }
}

// 菜单是 body 上的 fixed 浮层，表格横向/纵向滚动或窗口尺寸变化后坐标就失效了，直接收起。
// 例外：菜单自己在 max-height 里上下滚时不能收起（否则视口矮一点就点不动最后几项）。
function onMenuViewportChange(e: Event) {
  const t = e.target
  if (t instanceof Element && t.classList.contains('col-menu')) return
  closeMenus()
}
onMounted(() => {
  window.addEventListener('keydown', handleKeydown)
  // 捕获阶段监听滚动：vxe-table 用的是内部容器的滚动事件，capture 能先拿到并收起菜单
  window.addEventListener('scroll', onMenuViewportChange, true)
  window.addEventListener('resize', onMenuViewportChange)
  load(store.classId)
})
onUnmounted(() => {
  window.removeEventListener('keydown', handleKeydown)
  window.removeEventListener('scroll', onMenuViewportChange, true)
  window.removeEventListener('resize', onMenuViewportChange)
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
      <button class="btn" :disabled="importing" @click="onImport">
        {{ importing ? '导入中…' : '导入名单' }}
      </button>
      <button class="btn" :disabled="exporting" @click="onExport">
        {{ exporting ? '导出中…' : '导出 Excel' }}
      </button>
      <button
        class="btn"
        :disabled="odsExporting"
        title="导出 ODF 1.2 开放格式成绩单，另存为时自带「导出说明」sheet，适合十年归档"
        @click="onExportOds"
      >
        {{ odsExporting ? '导出中…' : '导出 ODS' }}
      </button>
      <button
        class="btn"
        :disabled="pdfExporting || unsaved"
        :title="unsaved ? '有未保存的修改，请先保存再导出' : '导出整班学期总评 PDF（每生一页）'"
        @click="onExportPdf"
      >
        {{ pdfExporting ? '生成中…' : '学期总评 PDF' }}
      </button>
      <button class="btn" :disabled="corrLoading" @click="toggleCorr">
        {{ corrOpen ? '收起订正' : '订正追踪' }}
      </button>
      <button class="btn" :disabled="!editor.students.length" @click="toggleComment">
        {{ cmtOpen ? '收起评语' : '学期评语' }}
      </button>
      <span class="spacer" />
      <!-- 导出 Excel 提示：保存成功后可点击「打开所在文件夹」直达文件 -->
      <span v-if="exportMsg" class="imp-msg">
        {{ exportMsg }}
        <button
          v-if="xlsxSavedPath"
          class="link-btn"
          title="在资源管理器中打开并选中该 Excel"
          @click="onRevealXlsx"
        >
          打开所在文件夹
        </button>
      </span>
      <span v-if="unsaved" class="unsaved">● 未保存 ({{ dirtyCount }})</span>
      <span v-else class="saved">✓ 已同步</span>
      <button class="btn primary" :disabled="editor.saving || !unsaved" @click="onSave">
        {{ editor.saving ? '保存中…' : '保存所有修改' }}
      </button>
    </div>

    <p v-if="editor.error" class="err">{{ editor.error }}</p>
    <p v-if="importMsg" class="imp-msg">{{ importMsg }}</p>
    <!-- ODS 归档导出提示：保存成功后可点击「打开所在文件夹」直达文件 -->
    <p v-if="odsMsg" class="imp-msg">
      {{ odsMsg }}
      <button
        v-if="odsSavedPath"
        class="link-btn"
        title="在资源管理器中打开并选中该 ODS"
        @click="onRevealOds"
      >
        打开所在文件夹
      </button>
    </p>
    <!-- 总评 PDF 导出提示：保存成功后可点击「打开所在文件夹」直达文件 -->
    <p v-if="pdfMsg" class="imp-msg">
      {{ pdfMsg }}
      <button
        v-if="pdfSavedPath"
        class="link-btn"
        title="在资源管理器中打开并选中该 PDF"
        @click="onRevealPdf"
      >
        打开所在文件夹
      </button>
    </p>

    <!-- 订正追踪面板：每作业一行，进度条 = 已订正 / 总行数 -->
    <div v-if="corrOpen" class="corr-panel">
      <div v-if="corrLoading" class="corr-empty">加载中…</div>
      <div v-else-if="corrRows.length === 0" class="corr-empty">该班还没有作业。</div>
      <div v-else class="corr-row" v-for="r in corrRows" :key="r.assignmentId">
        <span class="corr-name">{{ r.date }} {{ r.title }}</span>
        <div class="corr-bar">
          <div class="corr-fill" :style="{ width: corrPct(r) + '%' }" />
        </div>
        <span class="corr-num">
          已订正 {{ r.done }}/{{ r.total }}
          <template v-if="r.pending">· 待订正 {{ r.pending }}</template>
          <template v-if="r.reCorrect">· 二次订正 {{ r.reCorrect }}</template>
        </span>
      </div>
    </div>

    <!-- 学期评语：一次只处理一个学生，写的人看得见「这段话是给谁的」 -->
    <div v-if="cmtOpen" class="corr-panel cmt-panel">
      <div class="cmt-head">
        <span class="corr-name">学期评语</span>
        <select class="cmt-pick" :value="cmtStudentId ?? ''" @change="onPickStudent">
          <option v-for="s in editor.students" :key="s.id" :value="s.id">
            {{ s.studentNumber }} {{ s.name }}
          </option>
        </select>
        <span v-if="cmtSemester" class="cmt-sem">· {{ cmtSemester }}</span>
        <span class="spacer" />
      </div>
      <textarea
        v-model="cmtText"
        class="cmt-text"
        rows="4"
        :maxlength="COMMENT_MAX_LEN"
        placeholder="写给家长看的一段话：这学期的优点、要改的地方、假期的建议……（不超过 {COMMENT_MAX_LEN} 字，PDF 里约 3 行，超长会截断）"
      />
      <div class="cmt-foot">
        <span class="cmt-count">{{ cmtText.length }}/{{ COMMENT_MAX_LEN }}</span>
        <span class="spacer" />
        <span v-if="cmtMsg" class="cmt-msg">{{ cmtMsg }}</span>
        <button class="btn" :disabled="cmtSaving || cmtStudentId === null" @click="saveComment">
          {{ cmtSaving ? '保存中…' : '保存评语' }}
        </button>
        <button class="btn" @click="cmtOpen = false">关闭</button>
      </div>
    </div>

    <p class="tip">
      行=学生，列=每次作业。<b>交作业录入</b>：列头 ▾ 一键「全班按时」再改异常，或选区右键批量标记；
      键盘 1-4 依次设 按时/缺交/迟交/豁免，↑/↓ 换学生。成绩录入：字符直填 ·
      Alt+↑/↓ 切字段 · Alt+M 连续录入（回家作业默认等第，其余默认成绩）·
      Enter/F2 编辑 · Ctrl+Z/Y 撤销重做 · Delete 清空 · Esc 取消。
    </p>
    <p v-if="editor.quickScore" class="tip quick-tip">
      ● 连续录入中（{{ editor.activeField === 'grade' ? '等第：1优 / 2良 / 3及格 / 4待及格' : '成绩：直接输数字' }}）：↑/↓ 换学生，Alt+↑/↓ 换字段，Esc 退出。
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
              <button class="col-btn" :data-col-btn="ci" @click.stop="toggleColMenu(ci)">▾</button>
            </div>
            <!-- 菜单本体：Teleport 到 body，避免被 vxe 表头容器的 overflow:hidden 裁掉 -->
            <Teleport to="body">
              <div
                v-if="openColMenu === ci"
                class="col-menu"
                :style="{
                  left: colMenuPos.x + 'px',
                  top: colMenuPos.y + 'px',
                  maxHeight: colMenuPos.maxH + 'px',
                }"
                @click.stop
              >
                <!-- 录入入口：一键全班按时，其余三态按需改。
                     显示用老师语言（按时/缺交/迟交/豁免），落库值仍是
                     已交/未交/补交/免做——PG 历史数据与学期报告口径不能动。 -->
                <div class="mi primary-mi" @click="markColumn(ci, 'status', '已交', '全班按时')">
                  全班按时（一键）
                </div>
                <div class="mi-sep" />
                <div class="mi" @click="markColumn(ci, 'status', '未交', '全班缺交')">全班缺交</div>
                <div class="mi" @click="markColumn(ci, 'status', '补交', '全班迟交')">全班迟交</div>
                <div class="mi" @click="markColumn(ci, 'status', '免做', '全班豁免')">全班豁免</div>
                <div class="mi" @click="markColumn(ci, 'correction', '已订正', '全班标记·已订正')">
                  全班标记·已订正
                </div>
                <div class="mi" @click="markColumn(ci, 'correction', '待订正', '全班标记·待订正')">
                  全班标记·待订正
                </div>
                <div class="mi" @click="clearColumnScores(ci)">清空本列成绩</div>
                <div class="mi" @click="fillColumn(ci)">向下填充</div>
              </div>
            </Teleport>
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
.corr-panel {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0 0 10px;
  padding: 10px 14px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
.corr-row {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 36px;
}
.corr-name {
  width: 220px;
  font-size: 13px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.corr-bar {
  flex: 1;
  max-width: 420px;
  height: 10px;
  border-radius: 999px;
  background: var(--panel-2);
  border: 1px solid var(--border);
  overflow: hidden;
}
.corr-fill {
  height: 100%;
  background: var(--ok);
  transition: width 0.3s ease;
}
.corr-num {
  color: var(--muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.corr-empty {
  color: var(--muted);
  font-size: 13px;
}

/* 学期评语：一次一个学生的输入框 */
.cmt-head {
  display: flex;
  align-items: center;
  gap: 10px;
}
.cmt-pick {
  min-width: 180px;
  padding: 4px 8px;
  font-size: 13px;
  color: var(--text);
  background: var(--panel-2);
  border: 1px solid var(--border);
  border-radius: 6px;
}
.cmt-sem {
  color: var(--muted);
  font-size: 12px;
}
.cmt-text {
  width: 100%;
  box-sizing: border-box;
  padding: 8px 10px;
  font-size: 13px;
  line-height: 1.6;
  color: var(--text);
  background: var(--panel-2);
  border: 1px solid var(--border);
  border-radius: 8px;
  resize: vertical;
}
.cmt-text:focus {
  border-color: var(--accent, #4aa3ff);
  outline: none;
}
.cmt-foot {
  display: flex;
  align-items: center;
  gap: 10px;
}
.cmt-count {
  color: var(--muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.cmt-msg {
  color: var(--ok);
  font-size: 12px;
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
.quick-tip {
  color: #1a7f37;
  font-weight: 600;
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
/* 列头菜单是 Teleport 到 body 的浮层（见 toggleColMenu），必须是 fixed：
   用 absolute 会相对于最近定位祖先、坐标对不上，而且会被表格裁切。
   一律向下展开（见 placeColMenu）；max-height 由内联样式按按钮下方剩余空间
   动态给出，这里的值只是脚本未跑时的兜底。z-index 500 压过 vxe 的表格层级，
   又低于 .mask 弹窗（弹窗打开时会先收起菜单）。 */
.col-menu {
  position: fixed;
  z-index: 500;
  min-width: 172px;
  max-height: calc(100vh - 16px);
  overflow-y: auto;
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
/* 「打开所在文件夹」这类行内文字按钮：与提示同色系但可点击 */
.link-btn {
  margin-left: 8px;
  padding: 0;
  border: none;
  background: none;
  font-size: 13px;
  color: #1a7f45;
  text-decoration: underline;
  cursor: pointer;
}
.link-btn:hover {
  color: #145c32;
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
