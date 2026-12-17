// Phase 2 网格编辑大脑：响应式状态 + 全部编辑动作 + 两态键盘模型。
//
// 设计要点（对齐 spec）：
// - 所有编辑只写 `editor.dirty`（前端本地覆盖层），点「保存」才批量 invoke。
// - 单格四字段：status / score / grade / correction；等第与成绩并存，绝不互相覆盖。
// - 等第**不**随成绩自动联动（用户要求：录分只录分，等第留给老师手选）；gradeFromScore
//   阈值保留为导出常量，将来若加「自动等第」开关可复用。
// - 撤销/重做基于 before/after 快照；保存成功后清空 undo/redo（落库不可反悔）。
// - 键盘两态：navigating（格子选中，无控件激活）/ editing（控件激活）。
//   进入编辑后 activeField 保持不变，保证「85 Enter 92 Enter」连续打分流水线。

import { reactive } from 'vue'
import { listStudents, listAssignments, getSubmissions, getWarnings, saveSubmissionsBulk } from '@/api'
import type { AssignmentDto, StudentDto, SubmissionDto, WarningDto, CellField } from '@/types'

// ───────────────────────────── 常量 / 配置 ─────────────────────────────

export const FIELD_ORDER: CellField[] = ['status', 'score', 'grade', 'correction']
export const FIELD_LABELS: Record<CellField, string> = {
  status: '提交状态',
  score: '成绩',
  grade: '等第',
  correction: '订正状态',
}

/** 成绩→等第联动阈值（放配置，不硬编码在 UI，spec §1.2）。 */
export interface GradeThresholds {
  excellent: number
  good: number
  pass: number
}
export const GRADE_THRESHOLDS: GradeThresholds = { excellent: 90, good: 80, pass: 60 }
/** 等第选项；顺序与 SubmissionCell.vue 的下拉一致，数字键 1-4 据此映射。 */
export const GRADE_VALUES = ['优', '良', '及格', '待及格'] as const

/** 按分数阈值推导等第；非数字（如 'A'）或空值返回 null（不推导）。 */
export function gradeFromScore(score: string | null | undefined): string | null {
  if (score == null) return null
  const s = score.trim()
  if (s === '') return null
  const n = Number(s)
  if (!Number.isFinite(n)) return null
  if (n >= GRADE_THRESHOLDS.excellent) return GRADE_VALUES[0]
  if (n >= GRADE_THRESHOLDS.good) return GRADE_VALUES[1]
  if (n >= GRADE_THRESHOLDS.pass) return GRADE_VALUES[2]
  return GRADE_VALUES[3]
}

// ───────────────────────────── 类型 ─────────────────────────────

type DirtyCell = Partial<Record<CellField, string>>

interface Focused {
  row: number
  col: number
}
type Mode = { kind: 'navigating' } | { kind: 'editing'; field: CellField }
interface SelectionRect {
  r1: number
  c1: number
  r2: number
  c2: number
}
interface UndoEntry {
  key: string
  field: CellField
  before: string
  after: string
}
interface UndoBatch {
  label: string
  entries: UndoEntry[]
}

export interface EditorState {
  students: StudentDto[]
  assignments: AssignmentDto[]
  baseline: Record<string, SubmissionDto>
  warnings: Record<number, WarningDto[]>
  focused: Focused | null
  mode: Mode
  activeField: CellField
  selection: SelectionRect | null
  dirty: Record<string, DirtyCell>
  undoStack: UndoBatch[]
  redoStack: UndoBatch[]
  expandAll: boolean
  loading: boolean
  saving: boolean
  error: string
  classId: number
  /** 键盘输入可打印字符时，预填进成绩框的字符（由单元格消费后清空）。 */
  pendingSeed: string | null
  /** 进入编辑态时记录的字段原值，供 Esc 还原。 */
  editSnapshot: { key: string; field: CellField; value: string } | null
  /**
   * 连续录分模式（Alt+M）：成绩框提交后不退出编辑态，上下键换学生继续录。
   * 这是键盘流水线开关，不属于单元格数据，不进 undo 栈。
   */
  quickScore: boolean
}

export const editor = reactive<EditorState>({
  students: [],
  assignments: [],
  baseline: {},
  warnings: {},
  focused: null,
  mode: { kind: 'navigating' },
  activeField: 'status',
  selection: null,
  dirty: {},
  undoStack: [],
  redoStack: [],
  expandAll: false,
  loading: false,
  saving: false,
  error: '',
  classId: 0,
  pendingSeed: null,
  editSnapshot: null,
  quickScore: false,
})

// ───────────────────────────── 内部工具 ─────────────────────────────

function cellKey(sid: number, aid: number): string {
  return `${sid}:${aid}`
}

function clamp(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v))
}

function baselineCell(sid: number, aid: number) {
  const d = editor.baseline[cellKey(sid, aid)]
  return {
    status: d?.status ?? '未交',
    score: d?.score ?? '',
    grade: d?.gradeLevel ?? '',
    correction: d?.correctionStatus ?? '无需订正',
  }
}

/** 单元格当前生效值（dirty 覆盖 baseline）。空串表示已清空。 */
export function effective(sid: number, aid: number) {
  const b = baselineCell(sid, aid)
  const d = editor.dirty[cellKey(sid, aid)]
  return {
    status: d?.status ?? b.status,
    score: d?.score ?? b.score,
    grade: d?.grade ?? b.grade,
    correction: d?.correction ?? b.correction,
  }
}

function cellAt(f: Focused): { sid: number; aid: number } {
  return {
    sid: editor.students[f.row].id,
    aid: editor.assignments[f.col].id,
  }
}

function baseField(key: string, field: CellField): string {
  const [sid, aid] = key.split(':').map(Number)
  return baselineCell(sid, aid)[field]
}

/** dirty 与 baseline 完全一致则视为无改动（清理该格）。 */
function sameAsBaseline(key: string, d: DirtyCell): boolean {
  const [sid, aid] = key.split(':').map(Number)
  const b = baselineCell(sid, aid)
  return (
    (d.status ?? b.status) === b.status &&
    (d.score ?? b.score) === b.score &&
    (d.grade ?? b.grade) === b.grade &&
    (d.correction ?? b.correction) === b.correction
  )
}

/** 把某字段设成指定值，返回改动前的值；与 baseline 一致则清理该格。 */
function applyValueToDirty(key: string, field: CellField, value: string): string {
  const d = { ...(editor.dirty[key] ?? {}) }
  const prev = d[field] ?? baseField(key, field)
  d[field] = value
  if (sameAsBaseline(key, d)) delete editor.dirty[key]
  else editor.dirty[key] = d
  return prev
}

function pushUndo(label: string, entries: UndoEntry[]): void {
  if (entries.length === 0) return
  editor.undoStack.push({ label, entries })
  editor.redoStack = []
}

// ───────────────────────────── 编辑动作 ─────────────────────────────

/** 写入单字段改动（自动联动等第）。recordUndo=false 用于键盘 seed 等无需入栈场景。 */
export function applyEdit(
  sid: number,
  aid: number,
  field: CellField,
  value: string,
  opts?: { recordUndo?: boolean; label?: string },
): void {
  const key = cellKey(sid, aid)
  const cur = effective(sid, aid)
  const before = cur[field]
  if (before === value) return
  const d = { ...(editor.dirty[key] ?? {}) }
  d[field] = value
  const entries: UndoEntry[] = [{ key, field, before, after: value }]
  editor.dirty[key] = d
  if (opts?.recordUndo !== false) pushUndo(opts?.label ?? '编辑', entries)
}

/** 单元格控件提交（输入类在 Enter/Tab/blur 时调用）。 */
export function commitEdit(sid: number, aid: number, field: CellField, value: string): void {
  applyEdit(sid, aid, field, value)
}

export function undo(): void {
  const batch = editor.undoStack.pop()
  if (!batch) return
  const redo: UndoEntry[] = []
  for (const e of batch.entries) {
    const prev = applyValueToDirty(e.key, e.field, e.before)
    redo.push({ key: e.key, field: e.field, before: prev, after: e.before })
  }
  editor.redoStack.push({ label: batch.label, entries: redo })
}

export function redo(): void {
  const batch = editor.redoStack.pop()
  if (!batch) return
  const undoEntries: UndoEntry[] = []
  for (const e of batch.entries) {
    const prev = applyValueToDirty(e.key, e.field, e.after)
    undoEntries.push({ key: e.key, field: e.field, before: prev, after: e.after })
  }
  editor.undoStack.push({ label: batch.label, entries: undoEntries })
}

// ───────────────────────────── 焦点 / 选区 / 导航 ─────────────────────────────

function moveFocus(dr: number, dc: number, shift = false): void {
  if (!editor.focused) {
    if (editor.students.length && editor.assignments.length) editor.focused = { row: 0, col: 0 }
    return
  }
  const r = clamp(editor.focused.row + dr, 0, editor.students.length - 1)
  const c = clamp(editor.focused.col + dc, 0, editor.assignments.length - 1)
  editor.focused = { row: r, col: c }
  if (shift) {
    if (!editor.selection) editor.selection = { r1: r, c1: c, r2: r, c2: c }
    else {
      editor.selection.r2 = r
      editor.selection.c2 = c
    }
  } else {
    editor.selection = null
  }
  editor.mode = { kind: 'navigating' }
}

/** 鼠标点击单元格 / 控件时调用。editing 指定则直接进入该字段编辑并聚焦控件。 */
export function focusCell(
  row: number,
  col: number,
  opts?: { editing?: CellField; shift?: boolean },
): void {
  const r = clamp(row, 0, editor.students.length - 1)
  const c = clamp(col, 0, editor.assignments.length - 1)
  editor.focused = { row: r, col: c }
  if (opts?.shift) {
    if (!editor.selection) editor.selection = { r1: r, c1: c, r2: r, c2: c }
    else {
      editor.selection.r2 = r
      editor.selection.c2 = c
    }
  } else {
    editor.selection = null
  }
  if (opts?.editing) {
    editor.activeField = opts.editing
    enterEditing(opts.editing)
  } else {
    editor.mode = { kind: 'navigating' }
  }
}

export function selectAll(): void {
  if (!editor.students.length || !editor.assignments.length) return
  editor.selection = {
    r1: 0,
    c1: 0,
    r2: editor.students.length - 1,
    c2: editor.assignments.length - 1,
  }
}

export function inSelection(row: number, col: number): boolean {
  const s = editor.selection
  if (!s) return false
  const r1 = Math.min(s.r1, s.r2)
  const r2 = Math.max(s.r1, s.r2)
  const c1 = Math.min(s.c1, s.c2)
  const c2 = Math.max(s.c1, s.c2)
  return row >= r1 && row <= r2 && col >= c1 && col <= c2
}

export function isExpanded(row: number, col: number): boolean {
  if (editor.expandAll) return true
  if (editor.focused && editor.focused.row === row && editor.focused.col === col) return true
  return false
}

// ───────────────────────────── 编辑态进入 / 取消 ─────────────────────────────

function enterEditing(field: CellField): void {
  if (!editor.focused) return
  const { sid, aid } = cellAt(editor.focused)
  editor.editSnapshot = { key: cellKey(sid, aid), field, value: effective(sid, aid)[field] }
  editor.mode = { kind: 'editing', field }
}

export function cancelEdit(): void {
  if (editor.mode.kind === 'editing' && editor.editSnapshot) {
    const s = editor.editSnapshot
    const [sid, aid] = s.key.split(':').map(Number)
    const cur = effective(sid, aid)[s.field]
    if (cur !== s.value) {
      const d = { ...(editor.dirty[s.key] ?? {}) }
      if (d[s.field] === s.value) delete d[s.field]
      else d[s.field] = s.value
      if (Object.keys(d).length === 0) delete editor.dirty[s.key]
      else editor.dirty[s.key] = d
    }
  }
  editor.mode = { kind: 'navigating' }
  editor.editSnapshot = null
}

// ───────────────────────────── 状态 / 删除 ─────────────────────────────

/** 空格循环：已交→未交→补交→免做→已交。 */
export function cycleStatus(): void {
  if (!editor.focused) return
  const { sid, aid } = cellAt(editor.focused)
  const cur = effective(sid, aid).status
  const idx = ['已交', '未交', '补交', '免做'].indexOf(cur)
  const next = ['已交', '未交', '补交', '免做'][(idx + 1) % 4]
  applyEdit(sid, aid, 'status', next, { label: '切换状态' })
}

/** 数字键 1/2/3/4 直接设状态。 */
export function setStatusByDigit(n: number): void {
  if (!editor.focused) return
  const map = ['已交', '未交', '补交', '免做']
  if (n < 1 || n > map.length) return
  const { sid, aid } = cellAt(editor.focused)
  applyEdit(sid, aid, 'status', map[n - 1], { label: '设状态' })
}

/** Delete：清空本格四字段（成绩/等第置空；状态回未交、订正回无需订正）。 */
export function clearCell(): void {
  if (!editor.focused) return
  const { sid, aid } = cellAt(editor.focused)
  const key = cellKey(sid, aid)
  const cur = effective(sid, aid)
  const d = { ...(editor.dirty[key] ?? {}) }
  const entries: UndoEntry[] = []
  const set = (field: CellField, val: string) => {
    if (cur[field] !== val) {
      entries.push({ key, field, before: cur[field], after: val })
      d[field] = val
    }
  }
  set('status', '未交')
  set('score', '')
  set('grade', '')
  set('correction', '无需订正')
  if (Object.keys(d).length === 0) delete editor.dirty[key]
  else editor.dirty[key] = d
  pushUndo('清空', entries)
}

// ───────────────────────────── 批量操作 ─────────────────────────────

function rectBounds(r: SelectionRect): { r1: number; r2: number; c1: number; c2: number } {
  return {
    r1: Math.min(r.r1, r.r2),
    r2: Math.max(r.r1, r.r2),
    c1: Math.min(r.c1, r.c2),
    c2: Math.max(r.c1, r.c2),
  }
}

/** 对矩形选区批量设置某字段（合并为一个 undo 批次）。 */
export function batchMark(rect: SelectionRect, field: CellField, value: string, label: string): void {
  const { r1, r2, c1, c2 } = rectBounds(rect)
  const entries: UndoEntry[] = []
  for (let r = r1; r <= r2; r++) {
    for (let c = c1; c <= c2; c++) {
      const sid = editor.students[r].id
      const aid = editor.assignments[c].id
      const key = cellKey(sid, aid)
      const cur = effective(sid, aid)[field]
      if (cur === value) continue
      const d = { ...(editor.dirty[key] ?? {}) }
      d[field] = value
      entries.push({ key, field, before: cur, after: value })
      editor.dirty[key] = d
    }
  }
  pushUndo(label, entries)
  editor.selection = null
}

/** 整列批量：把某次作业列全部学生设为同一值。 */
export function batchMarkColumn(col: number, field: CellField, value: string, label: string): void {
  if (!editor.students.length) return
  batchMark(
    { r1: 0, c1: col, r2: editor.students.length - 1, c2: col },
    field,
    value,
    label,
  )
}

/** 向下填充：把选区/焦点所在格的值，向下填充到本列剩余选中行（仅 score）。 */
export function fillDown(col: number): void {
  if (!editor.focused) return
  const srcRow = editor.focused.row
  const { sid: srcSid, aid } = cellAt({ row: srcRow, col })
  const src = effective(srcSid, aid).score
  const r1 = editor.selection ? rectBounds(editor.selection).r1 : srcRow
  const r2 = editor.selection ? rectBounds(editor.selection).r2 : editor.students.length - 1
  const entries: UndoEntry[] = []
  for (let r = Math.max(srcRow + 1, r1); r <= r2; r++) {
    const sid = editor.students[r].id
    const key = cellKey(sid, aid)
    const cur = effective(sid, aid).score
    if (cur === src) continue
    const d = { ...(editor.dirty[key] ?? {}) }
    d.score = src
    entries.push({ key, field: 'score', before: cur, after: src })
    editor.dirty[key] = d
  }
  pushUndo('向下填充', entries)
}

// ───────────────────────────── 粘贴（成绩） ─────────────────────────────

export async function pasteScores(): Promise<void> {
  if (typeof navigator === 'undefined' || !('clipboard' in navigator)) return
  let text = ''
  try {
    text = await navigator.clipboard.readText()
  } catch {
    return
  }
  applyPaste(text)
}

/** 解析剪贴板文本（\n 分行、\t 分列），从锚点向下填成绩（只写 score，不动其它字段）。 */
export function applyPaste(text: string): void {
  const lines = text.replace(/\r/g, '').split('\n').map((l) => l.split('\t'))
  let r0 = 0
  let c0 = 0
  if (editor.selection) {
    const b = rectBounds(editor.selection)
    r0 = b.r1
    c0 = b.c1
  } else if (editor.focused) {
    r0 = editor.focused.row
    c0 = editor.focused.col
  }
  const entries: UndoEntry[] = []
  let r = r0
  for (const cells of lines) {
    if (r >= editor.students.length) break
    let c = c0
    for (const raw of cells) {
      if (c >= editor.assignments.length) break
      const val = raw.trim()
      if (val === '') {
        c++
        continue
      }
      const sid = editor.students[r].id
      const aid = editor.assignments[c].id
      const key = cellKey(sid, aid)
      const cur = effective(sid, aid).score
      if (cur === val) {
        c++
        continue
      }
      const d = { ...(editor.dirty[key] ?? {}) }
      d.score = val
      entries.push({ key, field: 'score', before: cur, after: val })
      editor.dirty[key] = d
      c++
    }
    r++
  }
  pushUndo('粘贴成绩', entries)
}

// ───────────────────────────── 保存 ─────────────────────────────

export async function save(): Promise<void> {
  if (editor.saving) return
  const deltas: { studentId: number; assignmentId: number; field: CellField; value: string | null }[] = []
  for (const [key, d] of Object.entries(editor.dirty)) {
    const [sid, aid] = key.split(':').map(Number)
    for (const field of FIELD_ORDER) {
      const v = d[field]
      if (v !== undefined) {
        // 空串表示清空（成绩/等第 → null）；状态/订正如为空回退默认由后端兜底
        deltas.push({ studentId: sid, assignmentId: aid, field, value: v === '' ? null : v })
      }
    }
  }
  if (deltas.length === 0) {
    editor.error = ''
    return
  }
  editor.saving = true
  editor.error = ''
  try {
    await saveSubmissionsBulk(editor.classId, deltas)
    // 落库后：重拉 baseline + 预警，清 dirty / undo / redo，圆点刷新
    await load(editor.classId)
    editor.dirty = {}
    editor.undoStack = []
    editor.redoStack = []
  } catch (e) {
    editor.error = '保存失败：' + String(e)
  } finally {
    editor.saving = false
  }
}

// ───────────────────────────── 数据加载 ─────────────────────────────

/** 纯数字学号按数值排，其余按自然序；空学号恒排最后（避免 NULL/空串插到中间）。 */
function compareStudentNumber(a: string, b: string): number {
  const ea = a.trim() === ''
  const eb = b.trim() === ''
  if (ea && eb) return 0
  if (ea) return 1
  if (eb) return -1
  const na = Number(a)
  const nb = Number(b)
  if (Number.isFinite(na) && Number.isFinite(nb) && a.trim() === String(na)) {
    return na - nb
  }
  return a.localeCompare(b, 'zh-CN')
}

export async function load(classId: number): Promise<void> {
  if (classId === 0) return
  editor.classId = classId
  editor.loading = true
  try {
    const [st, as, su, wa] = await Promise.all([
      listStudents(classId),
      listAssignments(classId),
      getSubmissions(classId),
      getWarnings(classId),
    ])
    // 后端 `get_students` 已 ORDER BY student_number，但学号常是短文本
    // （"2" 排到 "8" 之后 / 空值位置不定），前端再兜底一次，保证网格按学号升序。
    editor.students = [...st].sort((x, y) =>
      compareStudentNumber(x.studentNumber, y.studentNumber),
    )
    editor.assignments = as
    const map: Record<string, SubmissionDto> = {}
    for (const s of su) map[cellKey(s.studentId, s.assignmentId)] = s
    editor.baseline = map
    const wm: Record<number, WarningDto[]> = {}
    for (const w of wa) (wm[w.studentId] ??= []).push(w)
    editor.warnings = wm
    if (editor.focused) {
      editor.focused.row = clamp(editor.focused.row, 0, st.length - 1)
      editor.focused.col = clamp(editor.focused.col, 0, as.length - 1)
    }
  } finally {
    editor.loading = false
  }
}

// ───────────────────────────── 键盘（两态模型） ─────────────────────────────

function prevField(f: CellField): CellField {
  const i = FIELD_ORDER.indexOf(f)
  return FIELD_ORDER[(i - 1 + FIELD_ORDER.length) % FIELD_ORDER.length]
}
function nextField(f: CellField): CellField {
  const i = FIELD_ORDER.indexOf(f)
  return FIELD_ORDER[(i + 1) % FIELD_ORDER.length]
}

/** 当前聚焦的控件属于哪个字段（控件带 data-field，见 SubmissionCell.vue）。 */
function fieldOfElement(el: HTMLInputElement | HTMLSelectElement): CellField | null {
  const f = el.dataset.field
  return f === 'status' || f === 'score' || f === 'grade' || f === 'correction' ? f : null
}

/**
 * 把当前聚焦控件的值提交到 dirty。成绩框的值只在 @input 进 buffer，
 * commit 靠 Enter/change/blur；方向键换格/换字段时若不主动提交会丢刚敲的数字。
 */
function commitFocusedControl(): void {
  if (editor.mode.kind !== 'editing' || !editor.focused) return
  const f = editor.activeField
  const el = document.activeElement as HTMLInputElement | HTMLSelectElement | null
  if (!el || fieldOfElement(el) !== f) return
  const { sid, aid } = cellAt(editor.focused)
  commitEdit(sid, aid, f, el.value)
}

/** Alt+↑/↓ 在单格的四个字段间跳转（替换旧的 Alt+←/→），跳转后进入编辑态可直接录入。 */
function switchField(delta: number): void {
  commitFocusedControl()
  editor.activeField =
    delta < 0 ? prevField(editor.activeField) : nextField(editor.activeField)
  enterEditing(editor.activeField)
}

/**
 * Alt+M：切换连续录入模式。
 * 默认录成绩；但「回家作业」（examType=homework）通常只给等第不给分，
 * 所以当前列是回家作业时默认切到等第字段。上下键换学生后仍停留在该字段，
 * 实现「一个学生一个学生往下录」。
 */
export function toggleQuickScore(): void {
  if (!editor.students.length || !editor.assignments.length) return
  editor.quickScore = !editor.quickScore
  if (editor.quickScore) {
    // 尚未选中任何格时，从第一个学生/第一列开始，避免按了 Alt+M 没反应。
    if (!editor.focused) editor.focused = { row: 0, col: 0 }
    const aid = cellAt(editor.focused).aid
    const isHomework = editor.assignments.find((a) => a.id === aid)?.examType === 'homework'
    editor.activeField = isHomework ? 'grade' : 'score'
    enterEditing(editor.activeField)
  }
}

/** 绑定到 window 的全局 keydown。交给单元格控件自行处理的键不拦截。 */
export function handleKeydown(e: KeyboardEvent): void {
  const tag = (e.target as HTMLElement | null)?.tagName
  const inFormField = tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT'

  // Alt+↑/↓ 切字段：编辑态与导航态都要生效（编辑态先于 inFormField 判断，
  // 因为焦点正在成绩框/下拉框里，若不拦截就会被控件吃掉）。
  if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
    e.preventDefault()
    switchField(e.key === 'ArrowUp' ? -1 : 1)
    return
  }
  // Alt+M 切换连续录分模式（同样要在编辑态生效，便于随时退出）。
  if (e.altKey && (e.key === 'm' || e.key === 'M')) {
    e.preventDefault()
    toggleQuickScore()
    return
  }

  // —— 编辑态 ——
  if (editor.mode.kind === 'editing') {
    if (e.key === 'Escape') {
      e.preventDefault()
      if (editor.quickScore) editor.quickScore = false
      cancelEdit()
      return
    }
    // 上下键移动学生。成绩框是 text，上下键无原生行为，可安全拦截；
    // 连 select 也拦——老师录分时手在键盘上，不该被下拉框吞掉方向键。
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault()
      const f = editor.activeField
      commitFocusedControl()
      moveFocus(e.key === 'ArrowUp' ? -1 : 1, 0, e.shiftKey)
      if (editor.focused) editor.mode = { kind: 'editing', field: f }
      return
    }
    if (e.key === 'Enter' || e.key === 'Tab') {
      e.preventDefault()
      // 确认（控件的值已由各自 @change/@input 提交到 dirty）+ 下移/右移，activeField 不变
      moveFocus(e.key === 'Enter' ? 1 : 0, e.key === 'Tab' ? 1 : 0)
      if (editor.focused) editor.mode = { kind: 'editing', field: editor.activeField }
      return
    }
    // 连续录入且当前在等第字段：数字 1-4 直接设「优/良/及格/待及格」。
    // 等第是 select，上下键已用于换学生，没有原生快速选择方式，所以补这条。
    if (
      editor.quickScore &&
      editor.activeField === 'grade' &&
      e.key >= '1' &&
      e.key <= '4' &&
      !e.altKey
    ) {
      e.preventDefault()
      if (editor.focused) {
        const { sid, aid } = cellAt(editor.focused)
        applyEdit(sid, aid, 'grade', GRADE_VALUES[Number(e.key) - 1], { label: '设等第' })
      }
      return
    }
    return
  }

  // —— 导航态 ——
  if (!editor.focused) return
  // 顶部输入框等表单控件自行处理
  if (inFormField) return

  const mod = e.ctrlKey || e.metaKey
  if (mod && (e.key === 'z' || e.key === 'Z')) {
    e.preventDefault()
    if (e.shiftKey) redo()
    else undo()
    return
  }
  if (mod && (e.key === 'y' || e.key === 'Y')) {
    e.preventDefault()
    redo()
    return
  }
  if (mod && (e.key === 'a' || e.key === 'A')) {
    e.preventDefault()
    selectAll()
    return
  }
  if (mod) return

  if (e.key === 'Enter' || e.key === 'F2') {
    e.preventDefault()
    enterEditing(editor.activeField)
    return
  }
  if (e.key === ' ') {
    e.preventDefault()
    cycleStatus()
    return
  }
  if (e.key >= '1' && e.key <= '4') {
    e.preventDefault()
    setStatusByDigit(Number(e.key))
    return
  }
  // 注：Alt+1/2/3/4 与 Alt+←/→ 切字段均已移除（WebView 里 Alt 会触发菜单快捷键）。
  // 切字段统一用 Alt+↑/↓（见函数开头，在 FIELD_ORDER 里循环）。
  // 导航态下 Alt 其余组合不处理，避免误触菜单快捷键。
  if (e.altKey) return
  if (e.key === 'ArrowUp') {
    e.preventDefault()
    moveFocus(-1, 0, e.shiftKey)
    return
  }
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    moveFocus(1, 0, e.shiftKey)
    return
  }
  if (e.key === 'ArrowLeft') {
    e.preventDefault()
    moveFocus(0, -1, e.shiftKey)
    return
  }
  if (e.key === 'ArrowRight') {
    e.preventDefault()
    moveFocus(0, 1, e.shiftKey)
    return
  }
  if (e.key === 'Tab') {
    e.preventDefault()
    moveFocus(0, e.shiftKey ? -1 : 1)
    return
  }
  if (e.key === 'Delete') {
    e.preventDefault()
    clearCell()
    return
  }
  if (e.key === 'Escape') {
    e.preventDefault()
    editor.focused = null
    editor.selection = null
    return
  }
  // 可打印字符 → 激活成绩框并预填
  if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
    e.preventDefault()
    editor.activeField = 'score'
    editor.pendingSeed = e.key
    enterEditing('score')
    return
  }
}
