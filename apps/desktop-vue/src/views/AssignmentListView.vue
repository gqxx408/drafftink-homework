<script setup lang="ts">
// 作业列表页（源：desktop-homework-ui/pages/assignment-list.html）
// 统计卡 + 筛选（全部/有未交/待订正/二次订正、类型、搜索）+ 作业表格 + 批量导出 + 新建作业。
import { computed, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { store } from '@/store'
import ClassSelector from '@/components/ClassSelector.vue'
import {
  listAssignments,
  getSubmissions,
  getCorrectionSummary,
  createAssignment,
  exportGradesXlsx,
} from '@/api'
import { EXAM_TYPES, SUBJECTS, subjectTagClass } from '@/types'
import type { AssignmentDto, SubmissionDto, CorrectionRowDto } from '@/types'

const router = useRouter()
const loading = ref(true)
const assignments = ref<AssignmentDto[]>([])
const submissions = ref<SubmissionDto[]>([])
const corrections = ref<CorrectionRowDto[]>([])

const tab = ref<'all' | 'missing' | 'pending' | 're'>('all')
const typeFilter = ref('')
const keyword = ref('')
const selected = ref<Set<number>>(new Set())

// 新建作业对话框
const showCreate = ref(false)
const naDate = ref(new Date().toISOString().slice(0, 10))
const naTitle = ref('')
const naType = ref('homework')
const naSubject = ref('')
const creating = ref(false)

async function load() {
  const cid = store.classId || store.classes[0]?.id || 0
  if (!cid) {
    loading.value = false
    return
  }
  loading.value = true
  try {
    const [a, s, c] = await Promise.all([
      listAssignments(cid),
      getSubmissions(cid),
      getCorrectionSummary(cid),
    ])
    assignments.value = a.slice().sort((x, y) => y.date.localeCompare(x.date))
    submissions.value = s
    corrections.value = c
  } finally {
    loading.value = false
  }
}
onMounted(load)
watch(() => store.classId, load)

const corrOf = (aId: number) => corrections.value.find((c) => c.assignmentId === aId)
const subsOf = (aId: number) => submissions.value.filter((s) => s.assignmentId === aId)
const submittedCount = (aId: number) =>
  subsOf(aId).filter((s) => s.status === '已交' || s.status === '补交').length
const missingCount = (aId: number) => subsOf(aId).filter((s) => s.status === '未交').length
const submitRate = (aId: number) => {
  const t = subsOf(aId).length
  return t ? Math.round((submittedCount(aId) / t) * 100) : 0
}
const examLabel = (t: string) => EXAM_TYPES.find((e) => e.value === t)?.label ?? t
const rateColor = (r: number) =>
  r >= 90 ? 'green' : r >= 80 ? 'orange' : 'red'

// 每行的派生数据
const rows = computed(() =>
  assignments.value.map((a) => {
    const c = corrOf(a.id)
    const rate = submitRate(a.id)
    const miss = missingCount(a.id)
    const total = c?.total ?? subsOf(a.id).length
    return {
      id: a.id,
      title: a.title,
      subject: a.subject,
      examType: a.examType,
      type: examLabel(a.examType),
      date: a.date,
      rate,
      rateColor: rateColor(rate),
      miss,
      done: c?.done ?? 0,
      pending: c?.pending ?? 0,
      re: c?.reCorrect ?? 0,
      total,
    }
  }),
)

// 标签计数
const tabCounts = computed(() => ({
  all: rows.value.length,
  missing: rows.value.filter((r) => r.miss > 0).length,
  pending: rows.value.filter((r) => r.pending > 0).length,
  re: rows.value.filter((r) => r.re > 0).length,
}))

// 过滤后的行
const filtered = computed(() =>
  rows.value.filter((r) => {
    if (typeFilter.value && r.examType !== typeFilter.value) return false
    if (keyword.value && !r.title.includes(keyword.value.trim())) return false
    if (tab.value === 'missing') return r.miss > 0
    if (tab.value === 'pending') return r.pending > 0
    if (tab.value === 're') return r.re > 0
    return true
  }),
)

// 班级级统计（不受筛选影响）
const stats = computed(() => {
  const n = rows.value.length
  const avgSubmit = n ? Math.round(rows.value.reduce((s, r) => s + r.rate, 0) / n) : 0
  const withTotal = rows.value.filter((r) => r.total > 0)
  const avgCorr = withTotal.length
    ? Math.round(
        withTotal.reduce((s, r) => s + (r.done / r.total) * 100, 0) / withTotal.length,
      )
    : 0
  const missPerson = rows.value.reduce((s, r) => s + r.miss, 0)
  const missAssign = rows.value.filter((r) => r.miss > 0).length
  const subjects = new Set(rows.value.map((r) => r.subject).filter(Boolean))
  return { total: n, avgSubmit, avgCorr, missPerson, missAssign, subjectCount: subjects.size }
})

const allChecked = computed(
  () => filtered.value.length > 0 && filtered.value.every((r) => selected.value.has(r.id)),
)
function toggleAll() {
  if (allChecked.value) filtered.value.forEach((r) => selected.value.delete(r.id))
  else filtered.value.forEach((r) => selected.value.add(r.id))
}
function toggleRow(id: number) {
  if (selected.value.has(id)) selected.value.delete(id)
  else selected.value.add(id)
}

async function doExport() {
  const cid = store.classId || store.classes[0]?.id || 0
  try {
    const p = await exportGradesXlsx(cid)
    if (p) alert(`已导出：${p}`)
  } catch (e) {
    alert(`导出失败：${(e as Error).message}`)
  }
}

async function doCreate() {
  const cid = store.classId || store.classes[0]?.id || 0
  if (!naTitle.value.trim()) {
    alert('请填写作业名称')
    return
  }
  creating.value = true
  try {
    await createAssignment(cid, naDate.value, naTitle.value.trim(), naType.value, naSubject.value)
    showCreate.value = false
    naTitle.value = ''
    await load()
  } catch (e) {
    alert(`新建失败：${(e as Error).message}`)
  } finally {
    creating.value = false
  }
}

function goDetail(id: number) {
  router.push(`/assignments/${id}`)
}
</script>

<template>
  <div class="hw">
    <header class="page-header">
      <div class="page-title-group">
        <h1 class="page-title">作业列表</h1>
        <p class="page-subtitle">近两次作业完成情况</p>
      </div>
      <div class="page-header-actions">
        <div class="search-input">
          <span class="search-icon">🔍</span>
          <input v-model="keyword" type="text" placeholder="搜索作业..." />
        </div>
        <button class="btn btn-secondary" @click="doExport">导出</button>
        <button class="btn btn-primary" @click="showCreate = true">＋ 新建作业</button>
      </div>
    </header>

    <ClassSelector />

    <!-- 筛选栏 -->
    <div class="filter-bar">
      <div class="segmented-tabs">
        <button class="tab-item" :class="{ active: tab === 'all' }" @click="tab = 'all'">
          全部 <span style="opacity: 0.7">{{ tabCounts.all }}</span>
        </button>
        <button class="tab-item" :class="{ active: tab === 'missing' }" @click="tab = 'missing'">
          有未交 <span style="opacity: 0.7">{{ tabCounts.missing }}</span>
        </button>
        <button class="tab-item" :class="{ active: tab === 'pending' }" @click="tab = 'pending'">
          待订正 <span style="opacity: 0.7">{{ tabCounts.pending }}</span>
        </button>
        <button class="tab-item" :class="{ active: tab === 're' }" @click="tab = 're'">
          二次订正 <span style="opacity: 0.7">{{ tabCounts.re }}</span>
        </button>
      </div>
      <div class="filter-right">
        <label class="dropdown">
          <span class="dropdown-label">类型：</span>
          <select
            class="dropdown-value"
            style="background: transparent; border: none; color: inherit; outline: none"
            v-model="typeFilter"
          >
            <option value="">全部</option>
            <option v-for="e in EXAM_TYPES" :key="e.value" :value="e.value">{{ e.label }}</option>
          </select>
        </label>
      </div>
    </div>

    <!-- 统计卡 -->
    <div class="stats-row">
      <div class="stat-card">
        <div class="stat-accent-bar stat-accent-muted"></div>
        <div class="stat-content">
          <div class="stat-label">总作业数</div>
          <div class="stat-value tabular-nums">{{ stats.total }}</div>
          <div class="stat-subtext">{{ stats.subjectCount }} 门学科</div>
        </div>
      </div>
      <div class="stat-card">
        <div class="stat-accent-bar stat-accent-green"></div>
        <div class="stat-content">
          <div class="stat-label">平均提交率</div>
          <div class="stat-value text-success tabular-nums">{{ stats.avgSubmit }}%</div>
          <div class="stat-subtext">按作业平均</div>
        </div>
      </div>
      <div class="stat-card">
        <div class="stat-accent-bar stat-accent-orange"></div>
        <div class="stat-content">
          <div class="stat-label">平均订正率</div>
          <div class="stat-value text-warning tabular-nums">{{ stats.avgCorr }}%</div>
          <div class="stat-subtext">按作业平均</div>
        </div>
      </div>
      <div class="stat-card">
        <div class="stat-accent-bar stat-accent-red"></div>
        <div class="stat-content">
          <div class="stat-label">未交人次</div>
          <div class="stat-value text-error tabular-nums">{{ stats.missPerson }}</div>
          <div class="stat-subtext">涉及 {{ stats.missAssign }} 项作业</div>
        </div>
      </div>
    </div>

    <!-- 表格 -->
    <div class="table-container">
      <table class="dt-table">
        <thead>
          <tr>
            <th class="col-checkbox">
              <span class="custom-checkbox" :class="{ checked: allChecked }" @click="toggleAll"></span>
            </th>
            <th>作业名称</th>
            <th style="text-align: center">学科</th>
            <th>类型</th>
            <th>日期</th>
            <th>提交率</th>
            <th>订正进度</th>
            <th style="text-align: right">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="r in filtered" :key="r.id" @click="goDetail(r.id)">
            <td class="col-checkbox" @click.stop>
              <span
                class="custom-checkbox"
                :class="{ checked: selected.has(r.id) }"
                @click="toggleRow(r.id)"
              ></span>
            </td>
            <td><div class="assignment-name">{{ r.title }}</div></td>
            <td style="text-align: center">
              <span v-if="r.subject" class="subject-tag" :class="subjectTagClass(r.subject)">
                {{ r.subject }}
              </span>
              <span v-else class="text-muted" style="font-size: 12px">—</span>
            </td>
            <td><span class="subject-tag">{{ r.type }}</span></td>
            <td><span class="date-text">{{ r.date }}</span></td>
            <td>
              <div class="submit-rate-cell">
                <div class="submit-rate-bar">
                  <div class="submit-rate-fill" :class="r.rateColor" :style="{ width: r.rate + '%' }"></div>
                </div>
                <span class="submit-rate-text" :class="r.rateColor">{{ r.rate }}%</span>
              </div>
            </td>
            <td>
              <div class="correction-cell">
                <div class="correction-bar">
                  <div class="correction-seg done" :style="{ width: (r.total ? (r.done / r.total) * 100 : 0) + '%' }"></div>
                  <div class="correction-seg pending" :style="{ width: (r.total ? (r.pending / r.total) * 100 : 0) + '%' }"></div>
                  <div class="correction-seg re" :style="{ width: (r.total ? (r.re / r.total) * 100 : 0) + '%' }"></div>
                </div>
                <div class="correction-text">
                  <span class="done-count">已订{{ r.done }}</span>
                  <span class="pending-count">待订{{ r.pending }}</span>
                  <span class="re-count">二订{{ r.re }}</span>
                </div>
              </div>
            </td>
            <td style="text-align: right">
              <div class="action-cell">
                <button class="link-btn" @click.stop="goDetail(r.id)">查看详情</button>
              </div>
            </td>
          </tr>
          <tr v-if="!loading && filtered.length === 0">
            <td colspan="8" class="empty-state">没有符合条件的作业</td>
          </tr>
          <tr v-if="loading"><td colspan="8" class="empty-state">加载中…</td></tr>
        </tbody>
      </table>

      <div class="bottom-bar">
        <div class="selected-count">已选 <strong>{{ selected.size }}</strong> 项</div>
        <div class="bottom-actions">
          <button class="bottom-btn" @click="doExport">批量导出</button>
        </div>
      </div>
    </div>

    <!-- 新建作业对话框 -->
    <div v-if="showCreate" class="modal-mask" @click.self="showCreate = false">
      <div class="modal">
        <div class="modal-title">新建作业</div>
        <label class="field">
          <span>名称</span>
          <input v-model="naTitle" type="text" placeholder="如：数学单元测试" />
        </label>
        <label class="field">
          <span>日期</span>
          <input v-model="naDate" type="date" />
        </label>
        <label class="field">
          <span>学科（可选）</span>
          <select v-model="naSubject">
            <option value="">未填</option>
            <option v-for="s in SUBJECTS" :key="s" :value="s">{{ s }}</option>
          </select>
        </label>
        <label class="field">
          <span>类型</span>
          <select v-model="naType">
            <option v-for="e in EXAM_TYPES" :key="e.value" :value="e.value">{{ e.label }}</option>
          </select>
        </label>
        <div class="modal-actions">
          <button class="btn btn-secondary" @click="showCreate = false">取消</button>
          <button class="btn btn-primary" :disabled="creating" @click="doCreate">
            {{ creating ? '创建中…' : '创建' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.modal-mask {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.5);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 50;
}
.modal {
  width: 360px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 20px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.modal-title {
  font-size: 16px;
  font-weight: 600;
}
.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  color: var(--muted);
}
.field input,
.field select {
  background: var(--panel-2);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 8px 10px;
  color: var(--text);
  font-size: 13px;
  font-family: inherit;
}
.modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
