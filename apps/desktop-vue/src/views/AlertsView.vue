<script setup lang="ts">
// 预警工作台（源：desktop-homework-ui/pages/alerts.html，替代旧 WarningsView）
// 分级筛选 + 分类卡 + 预警表格 + 标记已处理（真实 ackWarning）+ 批量处理。
import { computed, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { store } from '@/store'
import ClassSelector from '@/components/ClassSelector.vue'
import { getWarnings, ackWarning } from '@/api'
import { SUBJECTS } from '@/types'
import type { WarningDto, StudentDto } from '@/types'
import { listStudents } from '@/api'

const router = useRouter()
const loading = ref(true)
const warnings = ref<WarningDto[]>([])
const students = ref<StudentDto[]>([])

const tab = ref<'open' | 'urgent' | 'warn' | 'watch' | 'done'>('open')
const subjectFilter = ref('')
const typeFilter = ref('')
const timeFilter = ref('7')
const keyword = ref('')
const selected = ref<Set<string>>(new Set())

async function load() {
  const cid = store.classId || store.classes[0]?.id || 0
  if (!cid) {
    loading.value = false
    return
  }
  loading.value = true
  try {
    const [w, st] = await Promise.all([getWarnings(cid), listStudents(cid)])
    warnings.value = w
    students.value = st
  } finally {
    loading.value = false
  }
}
onMounted(load)
watch(() => store.classId, load)

const sevOf = (w: WarningDto): 'urgent' | 'warn' | 'watch' => {
  const s = (w.severity || '').toLowerCase()
  if (s.includes('high') || s.includes('urgent') || s.includes('紧急')) return 'urgent'
  if (s.includes('medium') || s.includes('warn') || s.includes('预警')) return 'warn'
  return 'watch'
}
const sevLabel: Record<string, string> = { urgent: '紧急', warn: '预警', watch: '关注' }
const isOpen = (w: WarningDto) => w.status === 'Open'

const subjectOf = (w: WarningDto): string => SUBJECTS.find((s) => w.reason.includes(s)) ?? '—'
type Cat = 'missing' | 'decline' | 'correction' | 'fluctuate' | 'other'
const catOf = (w: WarningDto): Cat => {
  const r = w.reason
  if (/缺交|未交|missing/i.test(r)) return 'missing'
  if (/下滑|下降|drop|decline/i.test(r)) return 'decline'
  if (/订正|逾期|correction/i.test(r)) return 'correction'
  if (/波动|fluctuat/i.test(r)) return 'fluctuate'
  return 'other'
}
const catLabel: Record<Cat, string> = {
  missing: '缺交预警',
  decline: '成绩下滑',
  correction: '订正逾期',
  fluctuate: '成绩波动',
  other: '其他',
}
const catTagClass: Record<Cat, string> = {
  missing: 'missing',
  decline: 'decline',
  correction: 'correction',
  fluctuate: 'fluctuate',
  other: 'other',
}

const studentOf = (id: number) => students.value.find((s) => s.id === id)

function relTime(iso: string): string {
  if (!iso) return '—'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return iso.slice(0, 10)
  const now = new Date()
  const dayDiff = Math.floor(
    (new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() -
      new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()) /
      86400000,
  )
  const hm = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
  if (dayDiff <= 0) return `今天 ${hm}`
  if (dayDiff === 1) return `昨天 ${hm}`
  return `${dayDiff}天前`
}

const rows = computed(() =>
  warnings.value.map((w) => {
    const st = studentOf(w.studentId)
    return {
      id: w.warningId,
      studentId: w.studentId,
      name: st?.name ?? `#${w.studentId}`,
      number: st?.studentNumber ?? '',
      reason: w.reason,
      subject: subjectOf(w),
      cat: catOf(w),
      catLabel: catLabel[catOf(w)],
      catClass: catTagClass[catOf(w)],
      sev: sevOf(w),
      sevLabel: sevLabel[sevOf(w)],
      open: isOpen(w),
      time: relTime(w.createdAt),
      ts: w.createdAt,
    }
  }),
)

// 分类卡（只统计待处理）
const categories = computed(() => {
  const open = rows.value.filter((r) => r.open)
  const byCat = (c: Cat) => open.filter((r) => r.cat === c)
  const missing = byCat('missing')
  return [
    { key: 'missing', cls: 'red', label: '提交问题', n: missing.length, desc: `未交 ${missing.length} 条` },
    { key: 'correction', cls: 'orange', label: '订正问题', n: byCat('correction').length, desc: '待订 / 二订' },
    { key: 'decline', cls: 'red', label: '成绩下滑', n: byCat('decline').length, desc: '连续下滑' },
    { key: 'fluctuate', cls: 'yellow', label: '成绩波动', n: byCat('fluctuate').length, desc: '小幅波动' },
  ]
})

const tabCounts = computed(() => {
  const open = rows.value.filter((r) => r.open)
  return {
    open: open.length,
    urgent: open.filter((r) => r.sev === 'urgent').length,
    warn: open.filter((r) => r.sev === 'warn').length,
    watch: open.filter((r) => r.sev === 'watch').length,
    done: rows.value.filter((r) => !r.open).length,
  }
})

const filtered = computed(() =>
  rows.value
    .filter((r) => {
      // 级别标签
      if (tab.value === 'open' && !r.open) return false
      if (tab.value === 'done' && r.open) return false
      if ((tab.value === 'urgent' || tab.value === 'warn' || tab.value === 'watch') && (!r.open || r.sev !== tab.value))
        return false
      // 学科
      if (subjectFilter.value && r.subject !== subjectFilter.value) return false
      // 类型
      if (typeFilter.value && r.cat !== typeFilter.value) return false
      // 时间
      if (timeFilter.value !== 'all' && r.open) {
        const days = Number(timeFilter.value)
        const age = (Date.now() - new Date(r.ts).getTime()) / 86400000
        if (!Number.isNaN(age) && age > days) return false
      }
      // 搜索
      if (keyword.value && !r.name.includes(keyword.value.trim()) && !r.reason.includes(keyword.value.trim()))
        return false
      return true
    })
    .sort((a, b) => {
      const order = { urgent: 0, warn: 1, watch: 2 }
      if (a.open !== b.open) return a.open ? -1 : 1
      return order[a.sev] - order[b.sev] || b.ts.localeCompare(a.ts)
    }),
)

const subjectOptions = computed(() => SUBJECTS.filter((s) => rows.value.some((r) => r.subject === s)))

async function markOne(id: string) {
  await ackWarning(id)
  await load()
}
async function batchMark() {
  for (const id of selected.value) {
    await ackWarning(id)
  }
  selected.value.clear()
  await load()
}

function goStudent(id: number) {
  router.push(`/students/${id}`)
}
</script>

<template>
  <div class="hw">
    <header class="page-header">
      <div class="page-title-group">
        <h1 class="page-title">预警中心</h1>
        <p class="page-subtitle">共 {{ tabCounts.open }} 条待处理</p>
      </div>
      <div class="page-header-actions">
        <div class="search-input">
          <span class="search-icon">🔍</span>
          <input v-model="keyword" type="text" placeholder="搜索学生、原因..." />
        </div>
      </div>
    </header>

    <ClassSelector />

    <!-- 分类卡 -->
    <section class="category-cards">
      <div v-for="c in categories" :key="c.key" class="category-card" :class="c.cls">
        <div class="category-label">{{ c.label }}</div>
        <div class="category-number" :class="c.cls">{{ c.n }}</div>
        <div class="category-desc">{{ c.desc }}</div>
      </div>
    </section>

    <!-- 筛选工具栏 -->
    <section class="filter-toolbar">
      <div class="severity-filter">
        <button class="severity-tab" :class="{ active: tab === 'open' }" @click="tab = 'open'">
          待处理 {{ tabCounts.open }}
        </button>
        <button class="severity-tab" :class="{ active: tab === 'urgent' }" @click="tab = 'urgent'">
          <span class="sev-dot sev-urgent"></span>紧急 {{ tabCounts.urgent }}
        </button>
        <button class="severity-tab" :class="{ active: tab === 'warn' }" @click="tab = 'warn'">
          <span class="sev-dot sev-warn"></span>预警 {{ tabCounts.warn }}
        </button>
        <button class="severity-tab" :class="{ active: tab === 'watch' }" @click="tab = 'watch'">
          <span class="sev-dot sev-watch"></span>关注 {{ tabCounts.watch }}
        </button>
        <button class="severity-tab" :class="{ active: tab === 'done' }" @click="tab = 'done'">
          已处理 {{ tabCounts.done }}
        </button>
      </div>
      <div class="filter-dropdowns">
        <select v-model="subjectFilter" class="filter-select">
          <option value="">学科：全部</option>
          <option v-for="s in subjectOptions" :key="s" :value="s">{{ s }}</option>
        </select>
        <select v-model="typeFilter" class="filter-select">
          <option value="">类型：全部</option>
          <option value="missing">缺交预警</option>
          <option value="correction">订正逾期</option>
          <option value="decline">成绩下滑</option>
          <option value="fluctuate">成绩波动</option>
        </select>
        <select v-model="timeFilter" class="filter-select">
          <option value="7">时间：近7天</option>
          <option value="3">近3天</option>
          <option value="30">近30天</option>
          <option value="all">全部</option>
        </select>
      </div>
    </section>

    <!-- 预警表格 -->
    <section class="alerts-table-wrapper">
      <table class="alerts-table">
        <thead>
          <tr>
            <th class="checkbox-cell">
              <span class="custom-checkbox"></span>
            </th>
            <th>级别</th>
            <th>学生</th>
            <th>原因</th>
            <th>学科</th>
            <th>时间</th>
            <th style="text-align: right">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="r in filtered" :key="r.id" :class="'severity-' + r.sev" @click="goStudent(r.studentId)">
            <td class="checkbox-cell" @click.stop>
              <span
                class="custom-checkbox"
                :class="{ checked: selected.has(r.id) }"
                @click="selected.has(r.id) ? selected.delete(r.id) : selected.add(r.id)"
              ></span>
            </td>
            <td>
              <span class="severity-label" :class="r.sev">
                <span class="sev-dot" :class="r.sev"></span>{{ r.sevLabel }}
              </span>
            </td>
            <td>
              <div class="student-name">{{ r.name }}</div>
              <div class="student-id">{{ r.number }}</div>
            </td>
            <td>
              <div class="reason-text">{{ r.reason }}</div>
              <span class="reason-tag" :class="r.catClass">{{ r.catLabel }}</span>
            </td>
            <td>{{ r.subject }}</td>
            <td class="time-cell">{{ r.time }}</td>
            <td style="text-align: right">
              <div class="action-btns" @click.stop>
                <button class="btn-link" @click="goStudent(r.studentId)">查看</button>
                <button v-if="r.open" class="btn-link muted" @click="markOne(r.id)">标记已处理</button>
                <span v-else class="done-flag">已处理</span>
              </div>
            </td>
          </tr>
          <tr v-if="loading"><td colspan="7" class="empty-state">加载中…</td></tr>
          <tr v-else-if="filtered.length === 0"><td colspan="7" class="empty-state">没有符合条件的预警</td></tr>
        </tbody>
      </table>

      <div class="batch-bar">
        <div class="batch-info">
          <span class="batch-selected">已选 {{ selected.size }} 条预警</span>
          <span class="batch-total">共 {{ tabCounts.open }} 条待处理</span>
        </div>
        <div class="batch-actions">
          <button class="batch-btn" :disabled="selected.size === 0" @click="batchMark">批量标记已处理</button>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.category-cards {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 12px;
  margin-bottom: 16px;
}
@media (max-width: 900px) {
  .category-cards {
    grid-template-columns: repeat(2, 1fr);
  }
}
.category-card {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 14px 16px;
  position: relative;
  overflow: hidden;
}
.category-card::after {
  content: '';
  position: absolute;
  left: 0;
  top: 0;
  bottom: 0;
  width: 3px;
}
.category-card.red::after { background: var(--level-urgent); }
.category-card.orange::after { background: var(--level-warn); }
.category-card.yellow::after { background: var(--level-watch); }
.category-label {
  font-size: 12px;
  color: var(--muted);
}
.category-number {
  font-size: 26px;
  font-weight: 700;
  line-height: 1.2;
  font-variant-numeric: tabular-nums;
  margin: 4px 0 2px;
}
.category-number.red { color: var(--level-urgent); }
.category-number.orange { color: var(--level-warn); }
.category-number.yellow { color: var(--level-watch); }
.category-desc {
  font-size: 11px;
  color: var(--muted);
}

.filter-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 16px;
}
.severity-filter {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}
.severity-tab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 6px 12px;
  font-size: 13px;
  color: var(--muted);
  background: none;
  border: none;
  border-radius: 6px;
  cursor: pointer;
  font-family: inherit;
}
.severity-tab:hover { color: var(--text); }
.severity-tab.active {
  color: var(--accent);
  background: rgba(76, 141, 255, 0.1);
  font-weight: 500;
}
.filter-dropdowns {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.filter-select {
  height: 30px;
  padding: 0 8px;
  background: var(--panel-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  color: var(--text);
  font-size: 12px;
  font-family: inherit;
}

.alerts-table-wrapper {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  overflow: hidden;
}
.alerts-table {
  width: 100%;
  border-collapse: separate;
  border-spacing: 0;
  font-size: 13px;
}
.alerts-table th {
  text-align: left;
  font-weight: 500;
  font-size: 12px;
  color: var(--muted);
  padding: 10px 12px;
  background: var(--panel-2);
  border-bottom: 1px solid var(--border);
  white-space: nowrap;
}
.alerts-table td {
  padding: 12px;
  border-bottom: 1px solid var(--border);
  vertical-align: middle;
}
.alerts-table tbody tr {
  transition: background 0.15s;
  cursor: pointer;
}
.alerts-table tbody tr:hover {
  background: rgba(76, 141, 255, 0.04);
}
.alerts-table tbody tr:last-child td {
  border-bottom: none;
}
.checkbox-cell {
  width: 40px;
  text-align: center;
}
.severity-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
}
.severity-label.urgent { color: var(--level-urgent); }
.severity-label.warn { color: var(--level-warn); }
.severity-label.watch { color: var(--level-watch); }
.student-name {
  font-size: 13px;
  font-weight: 500;
}
.student-id {
  font-size: 11px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}
.reason-text {
  font-size: 13px;
  margin-bottom: 4px;
}
.reason-tag {
  display: inline-block;
  padding: 1px 7px;
  border-radius: 5px;
  font-size: 10px;
  font-weight: 500;
}
.reason-tag.missing { background: rgba(255, 92, 92, 0.15); color: var(--level-urgent); }
.reason-tag.decline { background: rgba(255, 92, 92, 0.15); color: var(--level-urgent); }
.reason-tag.correction { background: rgba(255, 209, 102, 0.15); color: var(--level-warn); }
.reason-tag.fluctuate { background: rgba(184, 161, 60, 0.18); color: var(--level-watch); }
.reason-tag.other { background: rgba(154, 163, 178, 0.15); color: var(--muted); }
.time-cell {
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
}
.action-btns {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 10px;
}
.btn-link {
  font-size: 12px;
  color: var(--accent);
  background: none;
  border: none;
  cursor: pointer;
  padding: 0;
  font-family: inherit;
  white-space: nowrap;
}
.btn-link.muted { color: var(--muted); }
.btn-link.muted:hover { color: var(--text); }
.done-flag {
  font-size: 12px;
  color: var(--level-ok);
}

.batch-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 16px;
  border-top: 1px solid var(--border);
  flex-wrap: wrap;
}
.batch-info {
  display: flex;
  gap: 12px;
  font-size: 13px;
  color: var(--muted);
}
.batch-selected strong,
.batch-selected {
  color: var(--text);
}
.batch-actions {
  display: flex;
  gap: 8px;
}
.batch-btn {
  height: 30px;
  padding: 0 12px;
  border-radius: 6px;
  font-size: 12px;
  font-weight: 500;
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  cursor: pointer;
  font-family: inherit;
}
.batch-btn:hover:not(:disabled) { background: var(--border); }
.batch-btn:disabled { opacity: 0.5; cursor: not-allowed; }
</style>
