<script setup lang="ts">
// 概览页（源：desktop-homework-ui/pages/dashboard.html）
// KPI 行 + 提交率趋势 + 订正概览 + 需要关注 + 近期作业，全部由本班真实/ Mock 数据算出。
import { computed, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { store } from '@/store'
import ClassSelector from '@/components/ClassSelector.vue'
import {
  listAssignments,
  getSubmissions,
  getWarnings,
  getCorrectionSummary,
  listStudents,
} from '@/api'
import { EXAM_TYPES, subjectTagClass } from '@/types'
import type {
  AssignmentDto,
  SubmissionDto,
  WarningDto,
  CorrectionRowDto,
  StudentDto,
} from '@/types'

const router = useRouter()
const loading = ref(true)
const assignments = ref<AssignmentDto[]>([])
const submissions = ref<SubmissionDto[]>([])
const warnings = ref<WarningDto[]>([])
const corrections = ref<CorrectionRowDto[]>([])
const students = ref<StudentDto[]>([])

function ymd(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}
const todayStr = ymd(new Date())

async function load() {
  const cid = store.classId || store.classes[0]?.id || 0
  if (!cid) {
    loading.value = false
    return
  }
  loading.value = true
  try {
    const [a, s, w, c, st] = await Promise.all([
      listAssignments(cid),
      getSubmissions(cid),
      getWarnings(cid),
      getCorrectionSummary(cid),
      listStudents(cid),
    ])
    // 日期倒序（新→旧）
    assignments.value = a.slice().sort((x, y) => y.date.localeCompare(x.date))
    submissions.value = s
    warnings.value = w
    corrections.value = c
    students.value = st
  } finally {
    loading.value = false
  }
}

onMounted(load)
watch(() => store.classId, load)

// ── 查询助手 ──
const studentOf = (id: number) => students.value.find((s) => s.id === id)
const examLabel = (t: string) => EXAM_TYPES.find((e) => e.value === t)?.label ?? t
const subsOf = (aId: number) => submissions.value.filter((s) => s.assignmentId === aId)
const submittedCount = (aId: number) =>
  subsOf(aId).filter((s) => s.status === '已交' || s.status === '补交').length
const missingCount = (aId: number) =>
  subsOf(aId).filter((s) => s.status === '未交').length
const submitRate = (aId: number) => {
  const t = subsOf(aId).length
  return t ? Math.round((submittedCount(aId) / t) * 100) : 0
}

// ── KPI ──
const todayAssignments = computed(() => assignments.value.filter((a) => a.date === todayStr))
const kpi = computed(() => {
  const tSub = todayAssignments.value.reduce((n, a) => n + submittedCount(a.id), 0)
  const tMiss = todayAssignments.value.reduce((n, a) => n + missingCount(a.id), 0)
  const pendingSubs = submissions.value.filter((s) => s.correctionStatus === '待订正')
  const reSubs = submissions.value.filter((s) => s.correctionStatus === '二次订正')
  const open = warnings.value.filter((w) => w.status === 'Open')
  const cnt = (sev: string) =>
    open.filter((w) => sevClass(w.severity) === sev).length
  return {
    today: todayAssignments.value.length,
    submitted: tSub,
    missing: tMiss,
    pending: pendingSubs.length,
    pendingStudents: new Set(pendingSubs.map((s) => s.studentId)).size,
    re: reSubs.length,
    alerts: open.length,
    urgent: cnt('urgent'),
    warn: cnt('warn'),
    watch: cnt('watch'),
  }
})

// ── 提交率趋势（近 12 次作业，旧→新） ──
const trend = computed(() =>
  assignments.value
    .slice(0, 12)
    .reverse()
    .map((a) => {
      const rate = submitRate(a.id)
      const color = rate >= 90 ? 'green' : rate >= 80 ? 'orange' : 'red'
      const h = Math.max(2, Math.round((rate / 100) * 150))
      return { id: a.id, label: a.date.slice(5), rate, color, h }
    }),
)

// ── 订正概览（按订正汇总累计） ──
const correctionOverview = computed(() => {
  let done = 0
  let pending = 0
  let re = 0
  let total = 0
  for (const c of corrections.value) {
    done += c.done
    pending += c.pending
    re += c.reCorrect
    total += c.total
  }
  const none = Math.max(0, total - done - pending - re)
  const sum = Math.max(1, done + pending + re + none)
  const pct = (n: number) => Math.round((n / sum) * 1000) / 10
  return {
    total: done + pending + re,
    done,
    pending,
    re,
    none,
    segs: [
      { cls: 'green', w: pct(done) },
      { cls: 'orange', w: pct(pending) },
      { cls: 'red', w: pct(re) },
      { cls: 'gray', w: pct(none) },
    ],
  }
})

// ── 需要关注（Open 预警，紧急优先，取前 6） ──
const watchList = computed(() => {
  const order: Record<string, number> = { urgent: 0, warn: 1, watch: 2 }
  return warnings.value
    .filter((w) => w.status === 'Open')
    .sort((a, b) => order[sevClass(a.severity)] - order[sevClass(b.severity)])
    .slice(0, 6)
    .map((w) => {
      const st = studentOf(w.studentId)
      return {
        id: w.studentId,
        name: st?.name ?? `#${w.studentId}`,
        number: st?.studentNumber ?? '',
        reason: w.reason,
        sev: sevClass(w.severity),
      }
    })
})

// ── 近期作业（前 5，带提交 + 订正进度） ──
const recent = computed(() => {
  const corr = new Map(corrections.value.map((c) => [c.assignmentId, c]))
  return assignments.value.slice(0, 5).map((a) => {
    const c = corr.get(a.id)
    const rate = submitRate(a.id)
    const corrSum = c ? c.done + c.pending + c.reCorrect : 0
    const corrRate = c && c.total ? Math.round((c.done / c.total) * 100) : 0
    return {
      id: a.id,
      title: a.title,
      subject: a.subject,
      type: examLabel(a.examType),
      date: a.date,
      rate,
      rateColor: rate >= 90 ? 'var(--hw-level-ok)' : rate >= 80 ? 'var(--hw-level-warn)' : 'var(--hw-level-urgent)',
      hasCorrection: !!c && corrSum > 0,
      corrRate,
      corrSegs: c
        ? [
            { w: c.total ? (c.done / c.total) * 100 : 0, color: 'var(--hw-level-ok)' },
            { w: c.total ? (c.pending / c.total) * 100 : 0, color: 'var(--hw-level-warn)' },
            { w: c.total ? (c.reCorrect / c.total) * 100 : 0, color: 'var(--hw-level-urgent)' },
          ]
        : [],
    }
  })
})

function sevClass(sev: string): 'urgent' | 'warn' | 'watch' {
  const s = (sev || '').toLowerCase()
  if (s.includes('high') || s.includes('urgent') || s.includes('紧急')) return 'urgent'
  if (s.includes('medium') || s.includes('warn') || s.includes('预警')) return 'warn'
  return 'watch'
}

function goStudent(id: number) {
  router.push(`/students/${id}`)
}
function goAssignment(id: number) {
  router.push(`/assignments/${id}`)
}

const nowLabel = computed(() => {
  const d = new Date()
  const week = ['日', '一', '二', '三', '四', '五', '六'][d.getDay()]
  return `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日 星期${week}`
})
</script>

<template>
  <div class="hw">
    <header class="page-header">
      <div class="page-title-group">
        <h1 class="page-title">概览</h1>
        <p class="page-subtitle">班级作业与预警一览</p>
      </div>
      <div class="page-header-actions">
        <ClassSelector />
        <span class="header-date">{{ nowLabel }}</span>
        <RouterLink to="/alerts" class="bell-icon" title="预警中心">
          🔔<span v-if="kpi.alerts > 0" class="bell-dot"></span>
        </RouterLink>
      </div>
    </header>

    <div v-if="loading" class="empty-state">加载中…</div>
    <div v-else-if="store.classes.length === 0" class="first-run">
      <div class="fr-icon">📚</div>
      <p class="fr-title">还没有班级</p>
      <p class="fr-sub">在右上角「班级」下拉里选「＋ 新建班级…」，或到左侧「班级与学生」页面创建第一个班级。</p>
    </div>
    <template v-else>
      <!-- KPI 行 -->
      <div class="kpi-row">
        <div class="kpi-card muted">
          <div class="kpi-label">今日作业</div>
          <div class="kpi-value">{{ kpi.today }}</div>
          <div class="kpi-sub">共 {{ todayAssignments.length }} 项</div>
        </div>
        <div class="kpi-card green">
          <div class="kpi-label">已交人数</div>
          <div class="kpi-value green">{{ kpi.submitted }}</div>
          <div class="kpi-sub">未交 {{ kpi.missing }} 人</div>
        </div>
        <div class="kpi-card orange">
          <div class="kpi-label">待订正</div>
          <div class="kpi-value orange">{{ kpi.pending }}</div>
          <div class="kpi-sub">{{ kpi.pendingStudents }} 名学生</div>
        </div>
        <div class="kpi-card red">
          <div class="kpi-label">二次订正</div>
          <div class="kpi-value red">{{ kpi.re }}</div>
          <div class="kpi-sub">需重点关注</div>
        </div>
        <div class="kpi-card blue">
          <div class="kpi-label">预警总数</div>
          <div class="kpi-value text-accent">{{ kpi.alerts }}</div>
          <div class="kpi-sub">紧急 {{ kpi.urgent }} · 预警 {{ kpi.warn }} · 关注 {{ kpi.watch }}</div>
        </div>
      </div>

      <!-- 趋势 + 订正概览 -->
      <div class="grid-2">
        <div class="card">
          <div class="card-header">
            <span class="card-title">提交率趋势</span>
            <span class="card-action">近 {{ trend.length }} 次作业</span>
          </div>
          <div v-if="trend.length" class="chart-container">
            <div class="chart-grid">
              <div class="chart-grid-line"></div>
              <div class="chart-grid-line"></div>
              <div class="chart-grid-line"></div>
              <div class="chart-grid-line"></div>
            </div>
            <div v-for="b in trend" :key="b.id" class="chart-bar-group">
              <div class="chart-bar" :class="b.color" :style="{ height: b.h + 'px' }">
                <span class="chart-bar-value">{{ b.rate }}%</span>
              </div>
              <span class="chart-label">{{ b.label }}</span>
            </div>
          </div>
          <div v-else class="empty-state">暂无作业数据</div>
        </div>

        <div class="card">
          <div class="card-header">
            <span class="card-title">订正概览</span>
            <RouterLink to="/assignments" class="card-action">查看详情 ›</RouterLink>
          </div>
          <div class="seg-bar-wrap">
            <div class="seg-bar-label">共 {{ correctionOverview.total }} 条待处理订正</div>
            <div class="seg-bar">
              <div
                v-for="(s, i) in correctionOverview.segs"
                :key="i"
                class="seg"
                :class="'seg-' + s.cls"
                :style="{ width: s.w + '%' }"
              ></div>
            </div>
          </div>
          <div class="seg-legend">
            <div class="legend-item">
              <span class="legend-dot green"></span><span class="legend-text">已订正</span>
              <span class="legend-count">{{ correctionOverview.done }}</span>
            </div>
            <div class="legend-item">
              <span class="legend-dot orange"></span><span class="legend-text">待订正</span>
              <span class="legend-count">{{ correctionOverview.pending }}</span>
            </div>
            <div class="legend-item">
              <span class="legend-dot red"></span><span class="legend-text">二次订正</span>
              <span class="legend-count">{{ correctionOverview.re }}</span>
            </div>
            <div class="legend-item">
              <span class="legend-dot gray"></span><span class="legend-text">无需订正</span>
              <span class="legend-count">{{ correctionOverview.none }}</span>
            </div>
          </div>
        </div>
      </div>

      <!-- 需要关注 + 近期作业 -->
      <div class="grid-2b">
        <div class="card">
          <div class="card-header">
            <span class="card-title">需要关注</span>
            <RouterLink to="/alerts" class="card-action">查看全部 ›</RouterLink>
          </div>
          <div v-if="watchList.length" class="student-grid">
            <button
              v-for="s in watchList"
              :key="s.id"
              class="student-card"
              :class="s.sev"
              @click="goStudent(s.id)"
            >
              <div class="student-avatar">{{ s.name.charAt(0) }}</div>
              <div class="student-info">
                <div class="student-name">
                  <span class="sev-dot" :class="'sev-' + s.sev"></span>{{ s.name }}
                </div>
                <div class="student-no">{{ s.number }}</div>
                <div class="student-reason">{{ s.reason }}</div>
              </div>
            </button>
          </div>
          <div v-else class="empty-state">暂无需要关注的预警 🎉</div>
        </div>

        <div class="card">
          <div class="card-header">
            <span class="card-title">近期作业</span>
            <RouterLink to="/assignments" class="card-action">全部作业 ›</RouterLink>
          </div>
          <div v-if="recent.length" class="assign-list">
            <button v-for="a in recent" :key="a.id" class="assign-row" @click="goAssignment(a.id)">
              <div class="assign-info">
                <div class="assign-title">
                  {{ a.title }}
                  <span v-if="a.subject" class="subject-tag" :class="subjectTagClass(a.subject)">
                    {{ a.subject }}
                  </span>
                  <span v-else class="subject-tag">{{ a.type }}</span>
                </div>
                <div class="assign-meta">{{ a.date }}</div>
              </div>
              <div class="assign-progress">
                <div class="prog-line">
                  <span class="prog-label">提交</span>
                  <div class="prog-bar">
                    <div class="prog-fill" :style="{ width: a.rate + '%', background: a.rateColor }"></div>
                  </div>
                  <span class="prog-val" :style="{ color: a.rateColor }">{{ a.rate }}%</span>
                </div>
                <div v-if="a.hasCorrection" class="prog-line">
                  <span class="prog-label">订正</span>
                  <div class="prog-bar">
                    <div class="prog-seg">
                      <div
                        v-for="(sg, i) in a.corrSegs"
                        :key="i"
                        :style="{ width: sg.w + '%', background: sg.color }"
                      ></div>
                    </div>
                  </div>
                  <span class="prog-val">{{ a.corrRate }}%</span>
                </div>
              </div>
              <span class="assign-arrow">›</span>
            </button>
          </div>
          <div v-else class="empty-state">暂无作业</div>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.first-run {
  background: var(--hw-panel);
  border: 1px solid var(--hw-border);
  border-radius: 12px;
  padding: 64px 24px;
  text-align: center;
}
.fr-icon {
  font-size: 40px;
  margin-bottom: 12px;
}
.fr-title {
  font-size: 18px;
  font-weight: 600;
  margin: 0 0 8px;
}
.fr-sub {
  font-size: 13px;
  color: var(--hw-text-muted);
  margin: 0;
  max-width: 420px;
  margin-inline: auto;
  line-height: 1.6;
}
</style>
