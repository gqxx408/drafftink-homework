<script setup lang="ts">
// 作业详情页（源：desktop-homework-ui/pages/assignment-detail.html）
// 某次作业的提交/订正统计 + 学生逐条提交表格（只读），行点学生画像。
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { store } from '@/store'
import {
  listAssignments,
  getSubmissions,
  listStudents,
  getWarnings,
} from '@/api'
import { EXAM_TYPES } from '@/types'
import type { AssignmentDto, SubmissionDto, StudentDto, WarningDto } from '@/types'

const route = useRoute()
const router = useRouter()
const assignmentId = Number(route.params.id)

const loading = ref(true)
const assignment = ref<AssignmentDto | null>(null)
const students = ref<StudentDto[]>([])
const subs = ref<SubmissionDto[]>([])
const warnings = ref<WarningDto[]>([])

const tab = ref<'all' | 'missing' | 'pending' | 're' | 'done'>('all')
const keyword = ref('')

async function load() {
  const cid = store.classId || store.classes[0]?.id || 0
  loading.value = true
  try {
    const [a, s, st, w] = await Promise.all([
      listAssignments(cid),
      getSubmissions(cid),
      listStudents(cid),
      getWarnings(cid),
    ])
    assignment.value = a.find((x) => x.id === assignmentId) ?? null
    subs.value = s.filter((x) => x.assignmentId === assignmentId)
    students.value = st
    warnings.value = w
  } finally {
    loading.value = false
  }
}
onMounted(load)

const examLabel = (t: string) => EXAM_TYPES.find((e) => e.value === t)?.label ?? t

// 学生 → 严重度（取该生最高档 Open 预警）
const sevOf = (studentId: number): 'urgent' | 'warn' | 'watch' | 'none' => {
  const ws = warnings.value.filter((w) => w.studentId === studentId && w.status === 'Open')
  if (ws.some((w) => /high|urgent|紧急/i.test(w.severity))) return 'urgent'
  if (ws.some((w) => /medium|warn|预警/i.test(w.severity))) return 'warn'
  if (ws.length) return 'watch'
  return 'none'
}
const corrCount = (c: string | undefined): string => {
  switch (c) {
    case '已订正':
      return '1次'
    case '二次订正':
      return '2次'
    case '待订正':
      return '0次'
    default:
      return '—'
  }
}

const rows = computed(() =>
  students.value
    .slice()
    .sort((a, b) => a.studentNumber.localeCompare(b.studentNumber))
    .map((st) => {
      const s = subs.value.find((x) => x.studentId === st.id)
      const status = s?.status ?? '未交'
      return {
        id: st.id,
        name: st.name,
        number: st.studentNumber,
        sev: sevOf(st.id),
        status,
        score: s?.score ?? null,
        correction: s?.correctionStatus ?? '无需订正',
        wrong: s?.wrongQuestions ?? null,
        corrCount: corrCount(s?.correctionStatus),
      }
    }),
)

const stats = computed(() => {
  const total = rows.value.length
  const submitted = rows.value.filter((r) => r.status === '已交' || r.status === '补交')
  const missing = rows.value.filter((r) => r.status === '未交').length
  const late = rows.value.filter((r) => r.status === '补交').length
  const done = submitted.filter((r) => r.correction === '已订正').length
  const pending = submitted.filter((r) => r.correction === '待订正').length
  const re = submitted.filter((r) => r.correction === '二次订正').length
  const none = submitted.filter((r) => r.correction === '无需订正').length
  const subN = submitted.length || 1
  return {
    total,
    submitted: submitted.length,
    missing,
    late,
    submitPct: total ? Math.round((submitted.length / total) * 100) : 0,
    done,
    pending,
    re,
    none,
    corrPct: Math.round((done / subN) * 100),
    pendingPct: Math.round((pending / subN) * 100),
    rePct: Math.round((re / subN) * 100),
  }
})

const tabCounts = computed(() => ({
  all: rows.value.length,
  missing: rows.value.filter((r) => r.status === '未交').length,
  pending: rows.value.filter((r) => r.correction === '待订正').length,
  re: rows.value.filter((r) => r.correction === '二次订正').length,
  done: rows.value.filter((r) => r.correction === '已订正').length,
}))

const filtered = computed(() =>
  rows.value.filter((r) => {
    if (keyword.value && !r.name.includes(keyword.value.trim()) && !r.number.includes(keyword.value.trim()))
      return false
    if (tab.value === 'missing') return r.status === '未交'
    if (tab.value === 'pending') return r.correction === '待订正'
    if (tab.value === 're') return r.correction === '二次订正'
    if (tab.value === 'done') return r.correction === '已订正'
    return true
  }),
)

const scoreClass = (s: string | null): string => {
  if (s == null || s === '') return 'score-none'
  const n = Number(s)
  if (Number.isNaN(n)) return 'score-none'
  return n >= 85 ? 'score-high' : n >= 60 ? 'score-mid' : 'score-low'
}
const statusBadge = (s: string): string =>
  s === '已交' ? 'badge-green' : s === '补交' ? 'badge-orange' : s === '免做' ? 'badge-gray' : 'badge-red'
const corrBadge = (c: string): string =>
  c === '已订正' ? 'badge-green' : c === '待订正' ? 'badge-orange' : c === '二次订正' ? 'badge-red' : 'badge-gray'

function goStudent(id: number) {
  router.push(`/students/${id}`)
}
</script>

<template>
  <div class="hw">
    <header class="page-header">
      <div>
        <div class="breadcrumb">
          <RouterLink to="/assignments">作业列表</RouterLink>
          <span class="sep">›</span>
          <span class="current">{{ assignment?.title ?? '作业详情' }}</span>
        </div>
        <h1 class="page-title">{{ assignment?.title ?? '作业详情' }}</h1>
        <p class="page-subtitle" v-if="assignment">
          <template v-if="assignment.subject">{{ assignment.subject }} · </template>{{ examLabel(assignment.examType) }} · {{ assignment.date }}
        </p>
      </div>
    </header>

    <div v-if="loading" class="empty-state">加载中…</div>
    <template v-else-if="assignment">
      <!-- 统计卡 -->
      <div class="stats-grid">
        <div class="detail-stat">
          <div class="detail-stat-header">
            <span class="detail-stat-title">提交情况</span>
            <span class="detail-stat-sub">共 {{ stats.total }} 人</span>
          </div>
          <div class="detail-big-row">
            <span class="detail-big success">{{ stats.submitPct }}%</span>
            <span class="detail-big-sub">{{ stats.submitted }} / {{ stats.total }}</span>
          </div>
          <div class="detail-progress">
            <div class="detail-progress-fill" :style="{ width: stats.submitPct + '%' }"></div>
          </div>
          <div class="detail-legend">
            <span class="legend-item"><span class="legend-dot green"></span>已交 {{ stats.submitted - stats.late }}</span>
            <span class="legend-item"><span class="legend-dot red"></span>未交 {{ stats.missing }}</span>
            <span class="legend-item"><span class="legend-dot orange"></span>补交 {{ stats.late }}</span>
          </div>
        </div>

        <div class="detail-stat">
          <div class="detail-stat-header">
            <span class="detail-stat-title">订正情况</span>
            <span class="detail-stat-sub">已交 {{ stats.submitted }} 人中</span>
          </div>
          <div class="detail-big-row">
            <span class="detail-big warning">{{ stats.corrPct }}%</span>
            <span class="detail-big-sub">{{ stats.done }} / {{ stats.submitted }}</span>
          </div>
          <div class="detail-progress-seg">
            <div class="seg seg-green" :style="{ width: stats.corrPct + '%' }"></div>
            <div class="seg seg-orange" :style="{ width: stats.pendingPct + '%' }"></div>
            <div class="seg seg-red" :style="{ width: stats.rePct + '%' }"></div>
          </div>
          <div class="detail-legend">
            <span class="legend-item"><span class="legend-dot green"></span>已订正 {{ stats.done }}</span>
            <span class="legend-item"><span class="legend-dot orange"></span>待订正 {{ stats.pending }}</span>
            <span class="legend-item"><span class="legend-dot red"></span>二次订正 {{ stats.re }}</span>
            <span class="legend-item"><span class="legend-dot gray"></span>无需订正 {{ stats.none }}</span>
          </div>
        </div>
      </div>

      <!-- 筛选工具栏 -->
      <div class="filter-toolbar">
        <div class="filter-tabs">
          <button class="filter-tab" :class="{ active: tab === 'all' }" @click="tab = 'all'">
            全部<span class="count">{{ tabCounts.all }}</span>
          </button>
          <button class="filter-tab" :class="{ active: tab === 'missing' }" @click="tab = 'missing'">
            未交<span class="count">{{ tabCounts.missing }}</span>
          </button>
          <button class="filter-tab" :class="{ active: tab === 'pending' }" @click="tab = 'pending'">
            待订正<span class="count">{{ tabCounts.pending }}</span>
          </button>
          <button class="filter-tab" :class="{ active: tab === 're' }" @click="tab = 're'">
            二次订正<span class="count">{{ tabCounts.re }}</span>
          </button>
          <button class="filter-tab" :class="{ active: tab === 'done' }" @click="tab = 'done'">
            已订正<span class="count">{{ tabCounts.done }}</span>
          </button>
        </div>
        <div class="search-input" style="width: 200px">
          <span class="search-icon">🔍</span>
          <input v-model="keyword" type="text" placeholder="搜索学生..." />
        </div>
        <span class="sort-note">排序：学号</span>
      </div>

      <!-- 学生表格 -->
      <div class="table-container">
        <table class="dt-table">
          <thead>
            <tr>
              <th>学生</th>
              <th>提交状态</th>
              <th style="text-align: right">成绩</th>
              <th>订正状态</th>
              <th>错题</th>
              <th style="text-align: center">订正次数</th>
              <th style="text-align: right">操作</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="r in filtered" :key="r.id" @click="goStudent(r.id)">
              <td>
                <div class="student-cell">
                  <span class="sev-dot" :class="r.sev === 'none' ? '' : 'sev-' + r.sev"></span>
                  <div class="student-info">
                    <div class="student-name">{{ r.name }}</div>
                    <div class="student-id">{{ r.number }}</div>
                  </div>
                </div>
              </td>
              <td><span class="badge" :class="statusBadge(r.status)">{{ r.status }}</span></td>
              <td style="text-align: right" class="score-cell" :class="scoreClass(r.score)">
                {{ r.score && r.score !== '' ? r.score : '—' }}
              </td>
              <td><span class="badge" :class="corrBadge(r.correction)">{{ r.correction }}</span></td>
              <td>
                <span v-if="r.wrong" class="wrong-tag" :title="r.wrong">{{ r.wrong }}</span>
                <span v-else class="text-muted" style="font-size: 12px">—</span>
              </td>
              <td style="text-align: center" class="correction-count">{{ r.corrCount }}</td>
              <td style="text-align: right">
                <button class="link-btn" @click.stop="goStudent(r.id)">查看</button>
              </td>
            </tr>
            <tr v-if="filtered.length === 0">
              <td colspan="7" class="empty-state">没有符合条件的学生</td>
            </tr>
          </tbody>
        </table>
      </div>
    </template>
    <div v-else class="empty-state">未找到该作业</div>
  </div>
</template>

<style scoped>
.breadcrumb {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  color: var(--muted);
  margin-bottom: 6px;
}
.breadcrumb a {
  color: var(--muted);
}
.breadcrumb a:hover {
  color: var(--accent);
}
.breadcrumb .sep {
  opacity: 0.6;
}
.breadcrumb .current {
  color: var(--text);
}

.stats-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 16px;
  margin-bottom: 16px;
}
@media (max-width: 900px) {
  .stats-grid {
    grid-template-columns: 1fr;
  }
}
.detail-stat {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 18px 20px;
}
.detail-stat-header {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: 12px;
}
.detail-stat-title {
  font-size: 15px;
  font-weight: 600;
}
.detail-stat-sub {
  font-size: 12px;
  color: var(--muted);
}
.detail-big-row {
  display: flex;
  align-items: baseline;
  gap: 10px;
  margin-bottom: 12px;
}
.detail-big {
  font-size: 32px;
  font-weight: 700;
  line-height: 1;
  font-variant-numeric: tabular-nums;
}
.detail-big.success { color: var(--level-ok); }
.detail-big.warning { color: var(--level-warn); }
.detail-big-sub {
  font-size: 13px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}
.detail-progress {
  height: 8px;
  background: var(--panel-2);
  border-radius: 9999px;
  overflow: hidden;
  margin-bottom: 12px;
}
.detail-progress-fill {
  height: 100%;
  background: var(--level-ok);
  border-radius: 9999px;
}
.detail-progress-seg {
  height: 8px;
  border-radius: 9999px;
  overflow: hidden;
  display: flex;
  background: var(--panel-2);
  margin-bottom: 12px;
}
.detail-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 16px;
  font-size: 12px;
  color: var(--muted);
}

.filter-toolbar {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 16px;
}
.filter-tabs {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}
.filter-tab {
  padding: 6px 12px;
  font-size: 13px;
  color: var(--muted);
  background: none;
  border: none;
  border-radius: 6px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-family: inherit;
}
.filter-tab:hover { color: var(--text); }
.filter-tab.active {
  color: var(--accent);
  font-weight: 500;
  background: rgba(76, 141, 255, 0.1);
}
.filter-tab .count {
  font-size: 11px;
  opacity: 0.7;
}
.sort-note {
  margin-left: auto;
  font-size: 12px;
  color: var(--muted);
}

.student-cell {
  display: flex;
  align-items: center;
  gap: 8px;
}
.student-info .student-name {
  font-size: 13px;
  font-weight: 500;
}
.student-info .student-id {
  font-size: 11px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}
.score-cell {
  font-variant-numeric: tabular-nums;
  font-weight: 600;
}
.score-cell.score-high { color: var(--level-ok); }
.score-cell.score-mid { color: var(--level-warn); }
.score-cell.score-low { color: var(--level-urgent); }
.score-cell.score-none { color: var(--muted); font-weight: 400; }
.correction-count {
  font-size: 12px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}
.wrong-tag {
  display: inline-block;
  max-width: 180px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  padding: 2px 8px;
  border-radius: 6px;
  font-size: 11px;
  background: var(--panel-2);
  color: var(--muted);
}
</style>
