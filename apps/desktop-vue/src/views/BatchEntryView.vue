<script setup lang="ts">
// 纸质作业快速录入：选一次作业 → 默认全班「按时」→ 把没交/迟交/豁免的改掉 → 一次保存。
// 目标是「10 秒录一个班」：老师批改时不需要逐格点成绩矩阵，也不碰分数。
//
// 复用现有 saveSubmissionsBulk 的 status 字段，不新建数据模型、不改后端。
import { computed, onMounted, ref, watch } from 'vue'
import { listStudents, listAssignments, getSubmissions, saveSubmissionsBulk } from '@/api'
import { store } from '@/store'
import type { StudentDto, AssignmentDto, SubmissionDto, SubmissionDeltaDto } from '@/types'

const STATUSES = [
  { key: '已交', label: '按时', cls: 's-ontime', mark: '✓' },
  { key: '补交', label: '迟交', cls: 's-late', mark: '!' },
  { key: '未交', label: '缺交', cls: 's-missing', mark: '✕' },
  { key: '免做', label: '豁免', cls: 's-excused', mark: '–' },
] as const
type StatusKey = (typeof STATUSES)[number]['key']

const loading = ref(true)
const saving = ref(false)
const msg = ref('')
const students = ref<StudentDto[]>([])
const assignments = ref<AssignmentDto[]>([])
const subs = ref<SubmissionDto[]>([])
const selectedId = ref<number | null>(null)
/** 当前录入状态：null = 沿用数据库原值；设置后 = 本次要改成的值。 */
const entries = ref<Map<number, StatusKey>>(new Map())

onMounted(async () => {
  const cid = store.classId || store.classes[0]?.id || 0
  loading.value = true
  try {
    const [sts, asg, s] = await Promise.all([
      listStudents(cid),
      listAssignments(cid),
      getSubmissions(cid),
    ])
    students.value = sts
    assignments.value = asg.slice().sort((a, b) => b.date.localeCompare(a.date))
    subs.value = s
    if (assignments.value.length) selectedId.value = assignments.value[0].id
  } finally {
    loading.value = false
  }
})

watch(selectedId, () => {
  msg.value = ''
  entries.value = new Map()
})

const selected = computed(() => assignments.value.find((a) => a.id === selectedId.value) ?? null)
const originalOf = (sid: number): StatusKey => {
  const s = subs.value.find(
    (x) => x.studentId === sid && x.assignmentId === selectedId.value,
  )
  const st = s?.status as StatusKey | undefined
  return st && STATUSES.some((x) => x.key === st) ? st : '未交'
}
const statusOf = (sid: number): StatusKey => entries.value.get(sid) ?? originalOf(sid)
const changedCount = computed(() => entries.value.size)

function setAll(key: StatusKey) {
  const m = new Map<number, StatusKey>()
  for (const st of students.value) m.set(st.id, key)
  entries.value = m
  msg.value = ''
}
function setOne(sid: number, key: StatusKey) {
  const m = new Map(entries.value)
  // 若选回原值，就从改动表里移除（避免无意义写入）
  if (key === originalOf(sid)) m.delete(sid)
  else m.set(sid, key)
  entries.value = m
}

async function save() {
  if (!selected.value || !students.value.length) return
  saving.value = true
  msg.value = ''
  try {
    // 只保存本次改动过的格子；没动的保持数据库原样。
    const deltas: SubmissionDeltaDto[] = []
    for (const [sid, key] of entries.value) {
      deltas.push({
        studentId: sid,
        assignmentId: selected.value.id,
        field: 'status',
        value: key,
      })
    }
    if (!deltas.length) {
      msg.value = '没有改动，无需保存。'
      return
    }
    const cid = store.classId || store.classes[0]?.id || 0
    await saveSubmissionsBulk(cid, deltas)
    // 更新本地基线，再清空改动表
    for (const d of deltas) {
      const idx = subs.value.findIndex(
        (x) => x.studentId === d.studentId && x.assignmentId === d.assignmentId,
      )
      if (idx >= 0) subs.value[idx] = { ...subs.value[idx], status: d.value ?? '' }
      else if (d.value)
        subs.value.push({
          studentId: d.studentId,
          assignmentId: d.assignmentId,
          status: d.value,
          score: null,
          correctionStatus: '无需订正',
          wrongQuestions: null,
          gradeLevel: null,
        })
    }
    entries.value = new Map()
    msg.value = `已保存 ${deltas.length} 条提交状态。`
  } catch (e) {
    msg.value = '保存失败：' + String(e)
  } finally {
    saving.value = false
  }
}

const counts = computed(() => {
  const c: Record<StatusKey, number> = { 已交: 0, 补交: 0, 未交: 0, 免做: 0 }
  for (const st of students.value) c[statusOf(st.id)]++
  return c
})
</script>

<template>
  <div class="hw">
    <header class="page-head">
      <div>
        <h1>交作业快速录入</h1>
        <p class="sub">纸质作业线下交，老师在这里 10 秒记一个班。不碰分数，只记交没交。</p>
      </div>
    </header>

    <div v-if="loading" class="empty-state">加载中…</div>
    <template v-else-if="students.length && assignments.length">
      <div class="toolbar">
        <label class="sel">
          <span>选择作业</span>
          <select v-model.number="selectedId">
            <option v-for="a in assignments" :key="a.id" :value="a.id">
              {{ a.date }} · {{ a.subject || a.examType }} · {{ a.title }}
            </option>
          </select>
        </label>
        <div class="quick">
          <span class="quick-label">一键全班：</span>
          <button v-for="s in STATUSES" :key="s.key" class="qbtn" :class="s.cls" @click="setAll(s.key)">
            全部{{ s.label }}
          </button>
        </div>
      </div>

      <div class="summary">
        <span v-for="s in STATUSES" :key="s.key" :class="s.cls">
          {{ s.label }} <b>{{ counts[s.key] }}</b>
        </span>
        <span class="changed">改动 {{ changedCount }} 人</span>
      </div>

      <div class="list">
        <div v-for="st in students" :key="st.id" class="row">
          <div class="who">
            <span class="name">{{ st.name }}</span>
            <span class="num">{{ st.studentNumber }}</span>
          </div>
          <div class="choices">
            <button
              v-for="s in STATUSES"
              :key="s.key"
              class="choice"
              :class="[s.cls, { on: statusOf(st.id) === s.key }]"
              @click="setOne(st.id, s.key)"
            >
              <i>{{ s.mark }}</i>{{ s.label }}
            </button>
          </div>
        </div>
      </div>

      <div class="footer">
        <span v-if="msg" class="msg">{{ msg }}</span>
        <button class="btn btn-primary" :disabled="saving || !changedCount" @click="save">
          {{ saving ? '保存中…' : `保存改动（${changedCount}）` }}
        </button>
      </div>
    </template>
    <div v-else class="empty-state">还没有学生或作业数据。先导入名单、添加作业。</div>
  </div>
</template>

<style scoped>
.hw { padding: 16px; }
.page-head { margin-bottom: 14px; }
.page-head h1 { margin: 0; font-size: 18px; font-weight: 600; }
.sub { margin: 4px 0 0; color: var(--muted); font-size: 12px; }
.empty-state { padding: 40px; text-align: center; color: var(--muted); }
.toolbar { display: flex; flex-wrap: wrap; gap: 16px; align-items: flex-end; margin-bottom: 12px; padding: 12px; border: 1px solid var(--border); border-radius: 10px; background: var(--panel); }
.sel { display: flex; flex-direction: column; gap: 6px; font-size: 12px; color: var(--muted); }
.sel select { padding: 7px 10px; border-radius: 8px; border: 1px solid var(--border); background: var(--panel-2); color: var(--text); font-size: 13px; min-width: 260px; }
.quick { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.quick-label { font-size: 12px; color: var(--muted); }
.qbtn { padding: 6px 10px; border: 1px solid var(--border); border-radius: 7px; background: var(--panel-2); color: var(--text); cursor: pointer; font-size: 12px; }
.summary { display: flex; flex-wrap: wrap; gap: 16px; margin-bottom: 10px; font-size: 12px; color: var(--muted); }
.summary b { color: var(--text); font-variant-numeric: tabular-nums; }
.changed { margin-left: auto; color: #4090ff; }
.list { border: 1px solid var(--border); border-radius: 10px; overflow: hidden; max-height: 65vh; overflow-y: auto; }
.row { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 7px 12px; border-bottom: 1px solid var(--border); }
.row:last-child { border-bottom: none; }
.row:hover { background: var(--secondary); }
.who { min-width: 140px; display: flex; flex-direction: column; }
.name { font-size: 13px; }
.num { font-size: 11px; color: var(--muted); }
.choices { display: flex; gap: 6px; }
.choice { display: inline-flex; align-items: center; gap: 4px; padding: 5px 9px; border: 1px solid var(--border); border-radius: 7px; background: var(--panel-2); color: var(--muted); cursor: pointer; font-size: 12px; opacity: 0.65; }
.choice i { font-style: normal; font-weight: 700; }
.choice.on { opacity: 1; font-weight: 600; border-color: currentColor; }
.choice:hover { opacity: 1; }
.s-ontime { color: var(--level-ok); }
.s-late { color: var(--level-warn); }
.s-missing { color: var(--level-urgent); }
.s-excused { color: var(--muted-foreground); }
.choice.s-ontime.on { background: rgba(140, 233, 154, 0.16); }
.choice.s-late.on { background: rgba(255, 209, 102, 0.16); }
.choice.s-missing.on { background: rgba(255, 92, 92, 0.16); }
.choice.s-excused.on { background: var(--secondary); }
.footer { display: flex; align-items: center; justify-content: flex-end; gap: 14px; margin-top: 14px; }
.msg { font-size: 12px; color: var(--muted); }
.btn { padding: 9px 16px; border-radius: 8px; border: 1px solid var(--border); background: var(--panel-2); color: var(--text); cursor: pointer; font-size: 13px; }
.btn-primary { background: #4090ff; border-color: #4090ff; color: #fff; }
.btn:disabled { opacity: 0.5; cursor: not-allowed; }
</style>
