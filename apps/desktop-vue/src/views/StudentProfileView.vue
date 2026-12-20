<script setup lang="ts">
// 学生画像页（源：desktop-homework-ui/pages/student-profile.html）
// 左：学生信息 + 核心指标 + 近期预警；中：作业历史时间线；右：订正追踪 + 掌握画像。
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { store } from '@/store'
import {
  listStudents,
  listAssignments,
  getSubmissions,
  getWarnings,
  getStudentMastery,
  getTeacherComment,
  saveTeacherComment,
} from '@/api'
import { EXAM_TYPES } from '@/types'
import type {
  StudentDto,
  AssignmentDto,
  SubmissionDto,
  WarningDto,
  KpMasteryView,
} from '@/types'

const route = useRoute()
const router = useRouter()
const studentId = Number(route.params.id)

const loading = ref(true)
const student = ref<StudentDto | null>(null)
const assignments = ref<AssignmentDto[]>([])
const subs = ref<SubmissionDto[]>([])
const warnings = ref<WarningDto[]>([])
const mastery = ref<KpMasteryView[]>([])

const tab = ref<'all' | 'missing' | 'pending' | 'done'>('all')

async function load() {
  const cid = store.classId || store.classes[0]?.id || 0
  loading.value = true
  try {
    const [sts, a, s, w] = await Promise.all([
      listStudents(cid),
      listAssignments(cid),
      getSubmissions(cid),
      getWarnings(cid),
    ])
    student.value = sts.find((x) => x.id === studentId) ?? null
    assignments.value = a.slice().sort((x, y) => y.date.localeCompare(x.date))
    subs.value = s.filter((x) => x.studentId === studentId)
    warnings.value = w.filter((x) => x.studentId === studentId)
    // 掌握画像（默认数学科；与错题模块默认科目一致）
    try {
      mastery.value = await getStudentMastery(studentId, '数学')
    } catch {
      mastery.value = []
    }
  } finally {
    loading.value = false
  }
}
onMounted(load)

const examLabel = (t: string) => EXAM_TYPES.find((e) => e.value === t)?.label ?? t
const subOf = (aId: number) => subs.value.find((x) => x.assignmentId === aId)
const submitted = computed(
  () => subs.value.filter((s) => s.status === '已交' || s.status === '补交').length,
)
const corrDone = computed(() => subs.value.filter((s) => s.correctionStatus === '已订正').length)
const corrPending = computed(
  () => subs.value.filter((s) => s.correctionStatus === '待订正').length,
)
const corrRe = computed(
  () => subs.value.filter((s) => s.correctionStatus === '二次订正').length,
)
const corrNone = computed(
  () => subs.value.filter((s) => s.correctionStatus === '无需订正').length,
)

const metrics = computed(() => {
  const total = assignments.value.length || 1
  const sub = submitted.value
  const need = corrDone.value + corrPending.value + corrRe.value
  return {
    count: assignments.value.length,
    submitPct: Math.round((sub / total) * 100),
    corrPct: need ? Math.round((corrDone.value / need) * 100) : 0,
  }
})

const severity = computed<'urgent' | 'warn' | 'watch' | 'ok'>(() => {
  const open = warnings.value.filter((w) => w.status === 'Open')
  if (open.some((w) => /high|urgent|紧急/i.test(w.severity))) return 'urgent'
  if (open.some((w) => /medium|warn|预警/i.test(w.severity))) return 'warn'
  if (open.length) return 'watch'
  return 'ok'
})
const severityLabel: Record<string, string> = {
  urgent: '紧急',
  warn: '预警',
  watch: '关注',
  ok: '正常',
}

const recentWarnings = computed(() =>
  warnings.value
    .filter((w) => w.status === 'Open')
    .sort((a, b) => b.createdAt.localeCompare(a.createdAt))
    .slice(0, 5)
    .map((w) => ({
      id: w.warningId,
      text: w.reason,
      sev: /high|urgent|紧急/i.test(w.severity)
        ? 'urgent'
        : /medium|warn|预警/i.test(w.severity)
          ? 'warn'
          : 'watch',
      date: (w.createdAt || '').slice(0, 10),
    })),
)

function dotClass(status: string | undefined, correction: string | undefined): string {
  if (status === '未交') return 'urgent'
  if (correction === '二次订正') return 'urgent'
  if (correction === '待订正') return 'warn'
  if (status === '补交') return 'warn'
  if (correction === '已订正') return 'ok'
  return 'watch'
}

const timeline = computed(() =>
  assignments.value.map((a) => {
    const s = subOf(a.id)
    const d = new Date(a.date + 'T00:00:00')
    const week = ['日', '一', '二', '三', '四', '五', '六'][d.getDay()] ?? ''
    return {
      id: a.id,
      day: a.date.slice(5),
      weekday: '周' + week,
      title: a.title,
      type: examLabel(a.examType),
      score: s?.score && s.score !== '' ? s.score : '—',
      status: s?.status ?? '未交',
      correction: s?.correctionStatus ?? '无需订正',
      wrong: s?.wrongQuestions ?? null,
      dot: dotClass(s?.status, s?.correctionStatus),
    }
  }),
)

const filteredTimeline = computed(() =>
  timeline.value.filter((t) => {
    if (tab.value === 'missing') return t.status === '未交'
    if (tab.value === 'pending') return t.correction === '待订正' || t.correction === '二次订正'
    if (tab.value === 'done') return t.correction === '已订正'
    return true
  }),
)

const tabCounts = computed(() => ({
  all: timeline.value.length,
  missing: timeline.value.filter((t) => t.status === '未交').length,
  pending: timeline.value.filter((t) => t.correction === '待订正' || t.correction === '二次订正').length,
  done: timeline.value.filter((t) => t.correction === '已订正').length,
}))

// ── 交作业情况明细表（用户要求：给每个学生一张表，显示交/缺情况与缺交作业内容）──
// 免做不计入应交（与提交率口径一致）；缺交清单只列「未交」——补交最终是交了。
const attendanceStats = computed(() => {
  const rows = timeline.value
  const count = (s: string) => rows.filter((t) => t.status === s).length
  const exempt = count('免做')
  // timeline 按日期倒序（最新在前）；连续缺交 = 从最新往前数未交。
  let currentMissingStreak = 0
  for (const t of rows) {
    if (t.status === '未交') currentMissingStreak++
    else break
  }
  // 最长按时 streak：遍历全序列，遇「已交」累加、其余清零，取历史最大。
  let run = 0
  let bestOnTimeStreak = 0
  for (let i = rows.length - 1; i >= 0; i--) {
    if (rows[i].status === '已交') {
      run++
      bestOnTimeStreak = Math.max(bestOnTimeStreak, run)
    } else {
      run = 0
    }
  }
  return {
    total: rows.length,
    due: rows.length - exempt,
    submitted: count('已交'),
    late: count('补交'),
    missing: count('未交'),
    exempt,
    currentMissingStreak,
    bestOnTimeStreak,
  }
})

/** 缺交清单：日期 + 学科类型 + 作业内容备注（title 即新建作业时填的 content）。 */
const missingList = computed(() =>
  timeline.value
    .filter((t) => t.status === '未交')
    .map((t) => ({ id: t.id, date: aDate(t.id), type: t.type, title: t.title })),
)

function aDate(assignmentId: number): string {
  const a = assignments.value.find((x) => x.id === assignmentId)
  return a?.date ?? ''
}

/** 导出这张表为 CSV（UTF-8 BOM，Excel 直接打开中文不乱码）。 */
function exportAttendanceCsv() {
  if (!student.value) return
  const head = ['日期', '学科/类型', '作业内容', '提交状态', '成绩', '等第', '订正状态']
  const rows = timeline.value.map((t) => [
    aDate(t.id),
    t.type,
    t.title,
    t.status,
    t.score,
    subOf(t.id)?.gradeLevel ?? '',
    t.correction,
  ])
  const esc = (v: string) => `"${String(v).replace(/"/g, '""')}"`
  const csv = '\uFEFF' + [head, ...rows].map((r) => r.map(esc).join(',')).join('\r\n')
  const blob = new Blob([csv], { type: 'text/csv;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = `作业交缺明细-${student.value.name}-${student.value.studentNumber}.csv`
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
}

const corrTotal = computed(() => corrDone.value + corrPending.value + corrRe.value + corrNone.value)
const corrPct = (n: number) => (corrTotal.value ? Math.round((n / corrTotal.value) * 1000) / 10 : 0)

const pendingList = computed(() =>
  timeline.value
    .filter((t) => t.correction === '待订正' || t.correction === '二次订正')
    .map((t) => ({ id: t.id, title: t.title, type: t.type, date: t.day, re: t.correction === '二次订正' })),
)

const masteryBars = computed(() =>
  mastery.value
    .slice()
    .sort((a, b) => a.pMastery - b.pMastery)
    .slice(0, 8)
    .map((m) => {
      const pct = Math.round(m.pMastery * 100)
      const color = m.level === '已掌握' ? 'green' : m.level === '不稳定' ? 'orange' : 'red'
      return { id: m.kpId, name: m.kpName, pct, color, level: m.level }
    }),
)

// ── 评语模态框（真实读写）──
const showComment = ref(false)
const commentText = ref('')
const commentSemester = ref('')
const saving = ref(false)
async function openComment() {
  showComment.value = true
  commentText.value = ''
  try {
    const cid = store.classId || store.classes[0]?.id || 0
    const c = await getTeacherComment(cid, studentId)
    commentText.value = c?.text ?? ''
    commentSemester.value = c?.semester ?? ''
  } catch {
    /* 忽略 */
  }
}
async function saveComment() {
  saving.value = true
  try {
    const cid = store.classId || store.classes[0]?.id || 0
    await saveTeacherComment(cid, studentId, commentText.value)
    showComment.value = false
  } catch (e) {
    alert(`保存失败：${(e as Error).message}`)
  } finally {
    saving.value = false
  }
}

function goAssignment(id: number) {
  router.push(`/assignments/${id}`)
}
</script>

<template>
  <div class="hw">
    <div v-if="loading" class="empty-state">加载中…</div>
    <div v-else-if="!student" class="empty-state">未找到该学生</div>
    <div v-else class="content-grid">
      <!-- 左栏 -->
      <div class="col-left">
        <div class="card student-info">
          <div class="student-avatar">{{ student.name.charAt(0) }}</div>
          <div class="student-name-row">
            <span class="student-name">{{ student.name }}</span>
            <span class="severity-badge" :class="'sev-' + severity">
              <span class="dot"></span>{{ severityLabel[severity] }}
            </span>
          </div>
          <div class="student-id">学号：{{ student.studentNumber }}</div>

          <div class="divider"></div>

          <div class="section-title">核心指标</div>
          <div class="stat-row">
            <span class="stat-label">作业次数</span>
            <span class="stat-value">{{ metrics.count }}</span>
          </div>
          <div class="stat-row">
            <span class="stat-label">提交率</span>
            <span class="stat-value" :class="metrics.submitPct >= 90 ? 'green' : metrics.submitPct >= 75 ? 'orange' : 'red'">
              {{ metrics.submitPct }}%
            </span>
          </div>
          <div class="stat-row">
            <span class="stat-label">订正率</span>
            <span class="stat-value" :class="metrics.corrPct >= 80 ? 'green' : metrics.corrPct >= 50 ? 'orange' : 'red'">
              {{ metrics.corrPct }}%
            </span>
          </div>

          <div class="warning-block">
            <div class="warning-header">
              <span class="section-title">近期预警</span>
              <RouterLink to="/alerts" class="warning-link">全部</RouterLink>
            </div>
            <div v-if="recentWarnings.length" class="warning-list">
              <div v-for="w in recentWarnings" :key="w.id" class="warning-item">
                <span class="sev-dot" :class="'sev-' + w.sev"></span>
                <span class="warning-text">{{ w.text }}</span>
                <span class="warning-date">{{ w.date }}</span>
              </div>
            </div>
            <div v-else class="warning-empty">暂无预警 🎉</div>
          </div>

          <div class="quick-actions">
            <button class="btn btn-primary" @click="openComment">查看评语</button>
          </div>
        </div>
      </div>

      <!-- 中栏：作业历史 -->
      <div class="col-middle">
        <div class="timeline-header">
          <h2 class="timeline-title">作业历史</h2>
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
            <button class="filter-tab" :class="{ active: tab === 'done' }" @click="tab = 'done'">
              已订正<span class="count">{{ tabCounts.done }}</span>
            </button>
          </div>
        </div>

        <div class="timeline-list">
          <div v-for="t in filteredTimeline" :key="t.id" class="timeline-item" @click="goAssignment(t.id)">
            <div class="timeline-date">
              <div class="timeline-date-day">{{ t.day }}</div>
              <div class="timeline-date-weekday">{{ t.weekday }}</div>
            </div>
            <div class="timeline-line-wrap">
              <div class="timeline-line"></div>
              <div class="timeline-dot" :class="t.dot"></div>
            </div>
            <div class="timeline-card">
              <div class="timeline-card-top">
                <span class="timeline-assignment">{{ t.title }}</span>
                <span class="subject-tag">{{ t.type }}</span>
              </div>
              <div class="timeline-card-middle">
                <span class="timeline-score" :class="t.score === '—' ? 'none' : ''">{{ t.score }}</span>
                <div class="timeline-badges">
                  <span class="badge" :class="t.status === '已交' ? 'badge-green' : t.status === '补交' ? 'badge-orange' : t.status === '免做' ? 'badge-gray' : 'badge-red'">
                    {{ t.status }}
                  </span>
                  <span class="badge" :class="t.correction === '已订正' ? 'badge-green' : t.correction === '待订正' ? 'badge-orange' : t.correction === '二次订正' ? 'badge-red' : 'badge-gray'">
                    {{ t.correction }}
                  </span>
                </div>
              </div>
              <div v-if="t.wrong" class="wrong-tag" :title="t.wrong">{{ t.wrong }}</div>
            </div>
          </div>
          <div v-if="filteredTimeline.length === 0" class="empty-state">暂无记录</div>
        </div>

        <!-- 交作业情况明细表（每生一张：统计 + 缺交清单 + 全量明细） -->
        <div class="attendance-card">
          <div class="attendance-head">
            <h3 class="attendance-title">交作业情况明细</h3>
            <button class="btn btn-secondary btn-small" @click="exportAttendanceCsv">导出 CSV</button>
          </div>

          <div class="attendance-stats">
            <span>应交 <b>{{ attendanceStats.due }}</b></span>
            <span class="stat-ok">按时 <b>{{ attendanceStats.submitted }}</b></span>
            <span class="stat-late">迟交 <b>{{ attendanceStats.late }}</b></span>
            <span class="stat-miss">缺交 <b>{{ attendanceStats.missing }}</b></span>
            <span v-if="attendanceStats.exempt" class="stat-exempt">豁免 <b>{{ attendanceStats.exempt }}</b></span>
          </div>
          <div class="streak-row">
            <span :class="{ 'streak-bad': attendanceStats.currentMissingStreak >= 2 }">
              连续缺交 <b>{{ attendanceStats.currentMissingStreak }}</b> 次
            </span>
            <span class="streak-good">最长按时连续 <b>{{ attendanceStats.bestOnTimeStreak }}</b> 次</span>
          </div>

          <div class="missing-block">
            <div class="missing-head">缺交作业（{{ missingList.length }}）</div>
            <div v-if="missingList.length" class="missing-table">
              <div v-for="m in missingList" :key="m.id" class="missing-row" @click="goAssignment(m.id)">
                <span class="missing-date">{{ m.date }}</span>
                <span class="missing-type">{{ m.type }}</span>
                <span class="missing-content">{{ m.title }}</span>
              </div>
            </div>
            <div v-else class="missing-empty">全部交齐 🎉</div>
          </div>

          <div class="attendance-table-wrap">
            <table class="attendance-table">
              <thead>
                <tr>
                  <th>日期</th><th>类型</th><th>作业内容</th><th>状态</th><th>成绩</th><th>等第</th><th>订正</th>
                </tr>
              </thead>
              <tbody>
                <tr
                  v-for="t in timeline"
                  :key="t.id"
                  :class="{ 'row-missing': t.status === '未交' }"
                  @click="goAssignment(t.id)"
                >
                  <td :title="aDate(t.id)">{{ t.day }}</td>
                  <td>{{ t.type }}</td>
                  <td class="cell-content">{{ t.title }}</td>
                  <td>{{ t.status }}</td>
                  <td>{{ t.score }}</td>
                  <td>{{ subOf(t.id)?.gradeLevel ?? '—' }}</td>
                  <td>{{ t.correction }}</td>
                </tr>
              </tbody>
            </table>
            <div v-if="timeline.length === 0" class="empty-state">暂无记录</div>
          </div>
        </div>
      </div>

      <!-- 右栏 -->
      <div class="col-right">
        <div class="card correction-card">
          <div class="card-header">订正追踪</div>
          <div class="segmented-bar">
            <div class="seg seg-green" :style="{ width: corrPct(corrDone) + '%' }"></div>
            <div class="seg seg-orange" :style="{ width: corrPct(corrPending) + '%' }"></div>
            <div class="seg seg-red" :style="{ width: corrPct(corrRe) + '%' }"></div>
            <div class="seg seg-gray" :style="{ width: corrPct(corrNone) + '%' }"></div>
          </div>
          <div class="legend-list">
            <div class="legend-item"><span class="legend-dot green"></span><span class="legend-label">已订正</span><span class="legend-count">{{ corrDone }}</span></div>
            <div class="legend-item"><span class="legend-dot orange"></span><span class="legend-label">待订正</span><span class="legend-count">{{ corrPending }}</span></div>
            <div class="legend-item"><span class="legend-dot red"></span><span class="legend-label">二次订正</span><span class="legend-count">{{ corrRe }}</span></div>
            <div class="legend-item"><span class="legend-dot gray"></span><span class="legend-label">无需订正</span><span class="legend-count">{{ corrNone }}</span></div>
          </div>
          <div class="pending-title">待订正 ({{ pendingList.length }})</div>
          <div class="pending-list">
            <div v-for="p in pendingList" :key="p.id" class="pending-item" @click="goAssignment(p.id)">
              <div class="pending-item-top">
                <span class="pending-name">{{ p.title }}</span>
                <span class="pending-subject">{{ p.type }}</span>
              </div>
              <div class="pending-item-bottom">
                <span class="pending-due" :class="p.re ? 'overdue' : ''">{{ p.re ? '二次订正' : p.date }}</span>
                <span class="link-btn">去订正 ›</span>
              </div>
            </div>
            <div v-if="pendingList.length === 0" class="warning-empty">全部已订正 🎉</div>
          </div>
        </div>

        <div class="card mastery-card">
          <div class="card-header">
            <span>掌握画像</span>
            <RouterLink to="/mistakes" class="card-header-link">详情 ›</RouterLink>
          </div>
          <div v-if="masteryBars.length" class="mastery-list">
            <div v-for="m in masteryBars" :key="m.id" class="mastery-item">
              <span class="mastery-name" :title="m.name">{{ m.name }}</span>
              <div class="mastery-bar">
                <div class="mastery-fill" :class="m.color" :style="{ width: m.pct + '%' }"></div>
              </div>
              <span class="mastery-pct">{{ m.pct }}%</span>
            </div>
          </div>
          <div v-else class="warning-empty">暂无掌握度数据</div>
        </div>
      </div>
    </div>

    <!-- 评语模态框 -->
    <div v-if="showComment" class="modal-mask" @click.self="showComment = false">
      <div class="modal">
        <div class="modal-title">教师寄语{{ commentSemester ? `（${commentSemester}）` : '' }}</div>
        <textarea v-model="commentText" class="comment-box" rows="6" placeholder="写给这位同学的学期评语…"></textarea>
        <div class="modal-actions">
          <button class="btn btn-secondary" @click="showComment = false">取消</button>
          <button class="btn btn-primary" :disabled="saving" @click="saveComment">
            {{ saving ? '保存中…' : '保存' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.content-grid {
  display: grid;
  grid-template-columns: 300px 1fr 320px;
  gap: 16px;
  align-items: start;
}
@media (max-width: 1200px) {
  .content-grid {
    grid-template-columns: 1fr;
  }
}
.col-left,
.col-middle,
.col-right {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

/* 左栏学生卡 */
.student-info {
  text-align: center;
}
.student-avatar {
  width: 56px;
  height: 56px;
  border-radius: 50%;
  background: var(--panel-2);
  color: var(--accent);
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 22px;
  font-weight: 600;
  margin: 0 auto 12px;
}
.student-name-row {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
}
.student-name {
  font-size: 18px;
  font-weight: 600;
}
.severity-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 9999px;
}
.severity-badge .dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
}
.severity-badge.sev-urgent { background: rgba(255, 92, 92, 0.15); color: var(--level-urgent); }
.severity-badge.sev-urgent .dot { background: var(--level-urgent); }
.severity-badge.sev-warn { background: rgba(255, 209, 102, 0.15); color: var(--level-warn); }
.severity-badge.sev-warn .dot { background: var(--level-warn); }
.severity-badge.sev-watch { background: rgba(184, 161, 60, 0.15); color: var(--level-watch); }
.severity-badge.sev-watch .dot { background: var(--level-watch); }
.severity-badge.sev-ok { background: rgba(140, 233, 154, 0.15); color: var(--level-ok); }
.severity-badge.sev-ok .dot { background: var(--level-ok); }
.student-id {
  font-size: 12px;
  color: var(--muted);
  margin-top: 4px;
}
.divider {
  height: 1px;
  background: var(--border);
  margin: 16px 0;
}
.section-title {
  font-size: 13px;
  font-weight: 600;
  text-align: left;
  margin-bottom: 8px;
}
.stat-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 6px 0;
  font-size: 13px;
}
.stat-label {
  color: var(--muted);
}
.stat-value {
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.stat-value.green { color: var(--level-ok); }
.stat-value.orange { color: var(--level-warn); }
.stat-value.red { color: var(--level-urgent); }
.warning-block {
  margin-top: 16px;
  text-align: left;
}
.warning-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.warning-link {
  font-size: 12px;
  color: var(--muted);
}
.warning-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 8px;
}
.warning-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}
.warning-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.warning-date {
  color: var(--muted);
  font-size: 11px;
}
.warning-empty {
  font-size: 12px;
  color: var(--muted);
  padding: 8px 0;
}
.quick-actions {
  margin-top: 16px;
}
.quick-actions .btn {
  width: 100%;
  justify-content: center;
}

/* 中栏时间线 */
.timeline-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
  flex-wrap: wrap;
  gap: 8px;
}
.timeline-title {
  font-size: 16px;
  font-weight: 600;
}
.filter-tabs {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}
.filter-tab {
  padding: 5px 10px;
  font-size: 12px;
  color: var(--muted);
  background: none;
  border: none;
  border-radius: 6px;
  cursor: pointer;
  display: inline-flex;
  gap: 4px;
  font-family: inherit;
}
.filter-tab.active {
  color: var(--accent);
  background: rgba(76, 141, 255, 0.1);
  font-weight: 500;
}
.filter-tab .count {
  opacity: 0.7;
  font-size: 11px;
}
.timeline-list {
  display: flex;
  flex-direction: column;
}
.timeline-item {
  display: flex;
  gap: 12px;
  cursor: pointer;
}
.timeline-date {
  width: 44px;
  flex-shrink: 0;
  text-align: right;
  padding-top: 10px;
}
.timeline-date-day {
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.timeline-date-weekday {
  font-size: 11px;
  color: var(--muted);
}
.timeline-line-wrap {
  width: 16px;
  flex-shrink: 0;
  position: relative;
  display: flex;
  justify-content: center;
}
.timeline-line {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 2px;
  background: var(--border);
}
.timeline-dot {
  position: relative;
  margin-top: 14px;
  width: 10px;
  height: 10px;
  border-radius: 50%;
  z-index: 1;
}
.timeline-dot.urgent { background: var(--level-urgent); }
.timeline-dot.warn { background: var(--level-warn); }
.timeline-dot.watch { background: var(--level-watch); }
.timeline-dot.ok { background: var(--level-ok); }
.timeline-card {
  flex: 1;
  min-width: 0;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 12px 14px;
  margin: 4px 0;
  transition: border-color 0.15s;
}
.timeline-item:hover .timeline-card {
  border-color: #3a4152;
}
.timeline-card-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.timeline-assignment {
  font-size: 13px;
  font-weight: 500;
}
.timeline-card-middle {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-top: 8px;
}
.timeline-score {
  font-size: 18px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}
.timeline-score.none {
  color: var(--muted);
  font-weight: 400;
  font-size: 14px;
}
.timeline-badges {
  display: flex;
  gap: 6px;
}
.wrong-tag {
  display: inline-block;
  margin-top: 8px;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  padding: 2px 8px;
  border-radius: 6px;
  font-size: 11px;
  background: var(--panel-2);
  color: var(--muted);
}

/* 右栏 */
.card-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 15px;
  font-weight: 600;
  margin-bottom: 14px;
}
.card-header-link {
  font-size: 12px;
  color: var(--muted);
  font-weight: 400;
}
.segmented-bar {
  height: 10px;
  border-radius: 9999px;
  overflow: hidden;
  display: flex;
  background: var(--panel-2);
  margin-bottom: 12px;
}
.legend-list {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px 12px;
  font-size: 12px;
}
.legend-item {
  display: flex;
  align-items: center;
  gap: 6px;
}
.legend-label {
  color: var(--muted);
}
.legend-count {
  margin-left: auto;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
}
.pending-title {
  font-size: 13px;
  font-weight: 600;
  margin: 16px 0 8px;
}
.pending-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.pending-item {
  background: var(--panel-2);
  border-radius: 8px;
  padding: 10px 12px;
  cursor: pointer;
}
.pending-item:hover {
  border: 1px solid var(--border);
}
.pending-item-top {
  display: flex;
  justify-content: space-between;
  font-size: 13px;
}
.pending-subject {
  font-size: 11px;
  color: var(--muted);
}
.pending-item-bottom {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-top: 6px;
}
.pending-due {
  font-size: 11px;
  color: var(--muted);
}
.pending-due.overdue {
  color: var(--level-urgent);
}

/* 掌握画像 */
.mastery-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.mastery-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}
.mastery-name {
  width: 90px;
  flex-shrink: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text);
}
.mastery-bar {
  flex: 1;
  height: 6px;
  background: var(--panel-2);
  border-radius: 9999px;
  overflow: hidden;
}
.mastery-fill {
  height: 100%;
  border-radius: 9999px;
}
.mastery-fill.green { background: var(--level-ok); }
.mastery-fill.orange { background: var(--level-warn); }
.mastery-fill.red { background: var(--level-urgent); }
.mastery-pct {
  width: 36px;
  text-align: right;
  font-variant-numeric: tabular-nums;
  color: var(--muted);
}

/* 模态框 */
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
  width: 440px;
  max-width: 92vw;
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
.comment-box {
  background: var(--panel-2);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 10px 12px;
  color: var(--text);
  font-size: 13px;
  font-family: inherit;
  resize: vertical;
}
.modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

/* ── 交作业情况明细表（每生一张）── */
.attendance-card {
  margin-top: 16px;
  padding: 14px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--card-bg, var(--panel));
}
.attendance-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}
.attendance-title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}
.btn-small {
  padding: 4px 10px;
  font-size: 12px;
}
.attendance-stats {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  font-size: 12px;
  color: var(--muted);
  margin-bottom: 12px;
}
.attendance-stats b {
  color: var(--text);
  font-variant-numeric: tabular-nums;
}
.attendance-stats .stat-ok b { color: var(--level-ok); }
.attendance-stats .stat-late b { color: var(--level-warn); }
.attendance-stats .stat-miss b { color: var(--level-urgent); }
.attendance-stats .stat-exempt b { color: var(--muted); }
.streak-row {
  display: flex;
  flex-wrap: wrap;
  gap: 16px;
  font-size: 12px;
  color: var(--muted);
  margin: 0 0 12px;
  padding: 6px 10px;
  border-radius: 6px;
  background: var(--panel-2);
}
.streak-row b { color: var(--text); font-variant-numeric: tabular-nums; }
.streak-row .streak-bad b { color: var(--level-urgent); }
.streak-row .streak-good b { color: var(--level-ok); }
.missing-block {
  margin-bottom: 12px;
}
.missing-head {
  font-size: 12px;
  font-weight: 600;
  color: var(--level-urgent);
  margin-bottom: 6px;
}
.missing-table {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.missing-row {
  display: flex;
  align-items: baseline;
  gap: 8px;
  padding: 5px 8px;
  border-radius: 6px;
  background: rgba(229, 72, 77, 0.08);
  cursor: pointer;
  font-size: 12px;
}
.missing-row:hover {
  background: rgba(229, 72, 77, 0.16);
}
.missing-date {
  font-variant-numeric: tabular-nums;
  color: var(--muted);
  flex-shrink: 0;
}
.missing-type {
  flex-shrink: 0;
  color: var(--muted);
}
.missing-content {
  color: var(--text);
  font-weight: 500;
}
.missing-empty {
  font-size: 12px;
  color: var(--level-ok);
}
.attendance-table-wrap {
  max-height: 320px;
  overflow-y: auto;
}
.attendance-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12px;
}
.attendance-table th,
.attendance-table td {
  padding: 5px 6px;
  text-align: left;
  border-bottom: 1px solid var(--border);
  white-space: nowrap;
}
.attendance-table th {
  position: sticky;
  top: 0;
  background: var(--card-bg, var(--panel));
  color: var(--muted);
  font-weight: 600;
}
.attendance-table tbody tr {
  cursor: pointer;
}
.attendance-table tbody tr:hover {
  background: rgba(64, 144, 255, 0.08);
}
.attendance-table tr.row-missing td {
  color: var(--level-urgent);
}
.attendance-table .cell-content {
  white-space: normal;
  min-width: 120px;
}
</style>
