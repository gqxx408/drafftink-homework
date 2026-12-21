<script setup lang="ts">
// 交作业情况图谱：行=学生，列=作业，四态色块（按时/迟交/缺交/豁免）。
// 数据口径与成绩页/学期报告完全一致（submissions.status 的四种状态），
// 不新建数据模型——这是教师本机/服务端已有数据的另一种视图。
//
// 三件事：
//   1. 班级热力图：整列红=那天全班交得差；整行红=该生频繁缺交
//   2. 缺交预警：连续缺交 ≥2 次、按时率明显下滑
//   3. 点击格子/学生 → 下钻成绩页或学生画像
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { listStudents, listAssignments, getSubmissions, getWarnings } from '@/api'
import { store } from '@/store'
import type { StudentDto, AssignmentDto, SubmissionDto, WarningDto } from '@/types'

// 状态口径：与 editor.ts / 学期报告一致
const STATUS = {
  已交: { label: '按时', cls: 'st-ontime', mark: '✓' },
  补交: { label: '迟交', cls: 'st-late', mark: '!' },
  未交: { label: '缺交', cls: 'st-missing', mark: '✕' },
  免做: { label: '豁免', cls: 'st-excused', mark: '–' },
} as const
type Status = keyof typeof STATUS

const router = useRouter()
const loading = ref(true)
const students = ref<StudentDto[]>([])
const assignments = ref<AssignmentDto[]>([])
const subs = ref<SubmissionDto[]>([])
const warnings = ref<WarningDto[]>([])

// 筛选：只看最近 N 次作业（默认全部，太多时横向滚动）
const maxCols = ref(20)

onMounted(async () => {
  const cid = store.classId || store.classes[0]?.id || 0
  loading.value = true
  try {
    const [sts, asg, s, w] = await Promise.all([
      listStudents(cid),
      listAssignments(cid),
      getSubmissions(cid),
      getWarnings(cid),
    ])
    students.value = sts
    assignments.value = asg.slice().sort((a, b) => a.date.localeCompare(b.date))
    subs.value = s
    warnings.value = w.filter((x) => x.status === 'Open')
  } finally {
    loading.value = false
  }
})

const cols = computed(() => assignments.value.slice(-maxCols.value))
const subMap = computed(() => {
  const m = new Map<string, Status>()
  for (const s of subs.value) {
    const st = s.status as Status
    if (st in STATUS) m.set(`${s.studentId}:${s.assignmentId}`, st)
  }
  return m
})
const statusOf = (sid: number, aid: number): Status | null =>
  subMap.value.get(`${sid}:${aid}`) ?? null

// 每行（学生）统计
const rows = computed(() =>
  students.value.map((st) => {
    const counts = { 已交: 0, 补交: 0, 未交: 0, 免做: 0 }
    for (const a of cols.value) {
      const s = statusOf(st.id, a.id)
      if (s) counts[s]++
    }
    const recorded = counts.已交 + counts.补交 + counts.未交 + counts.免做
    const due = recorded - counts.免做
    const onTimePct = due ? Math.round((counts.已交 / due) * 100) : 0
    return {
      id: st.id,
      name: st.name,
      studentNumber: st.studentNumber,
      counts,
      onTimePct,
      missing: counts.未交,
    }
  }),
)

// 每列（作业）缺交数——用于整列高亮
const colMissing = computed(() =>
  cols.value.map((a) => rows.value.filter((r) => statusOf(r.id, a.id) === '未交').length),
)

function colClass(missing: number): string {
  if (!cols.value.length) return ''
  const rate = missing / (students.value.length || 1)
  return rate >= 0.3 ? 'col-bad' : rate >= 0.15 ? 'col-warn' : ''
}

// 连续缺交预警：按日期排序，末尾连续 ≥2 次未交
const missingAlerts = computed(() =>
  rows.value
    .map((r) => {
      let streak = 0
      for (let i = cols.value.length - 1; i >= 0; i--) {
        if (statusOf(r.id, cols.value[i].id) === '未交') streak++
        else break
      }
      return { id: r.id, name: r.name, streak, missing: r.missing }
    })
    .filter((x) => x.streak >= 2)
    .sort((a, b) => b.streak - a.streak),
)

// 按时率下滑：把作业按日期对半，比较前半/后半按时率
const declining = computed(() =>
  rows.value
    .map((r) => {
      const half = Math.floor(cols.value.length / 2)
      if (half < 2) return { id: r.id, name: r.name, from: 0, to: 0, drop: 0 }
      const pct = (list: typeof cols.value) => {
        let due = 0
        let ok = 0
        for (const a of list) {
          const s = statusOf(r.id, a.id)
          if (s === '免做' || !s) continue
          due++
          if (s === '已交') ok++
        }
        return due ? Math.round((ok / due) * 100) : 0
      }
      const from = pct(cols.value.slice(0, half))
      const to = pct(cols.value.slice(half))
      return { id: r.id, name: r.name, from, to, drop: from - to }
    })
    .filter((x) => x.drop >= 20)
    .sort((a, b) => b.drop - a.drop),
)

function goStudent(id: number) {
  router.push(`/students/${id}`)
}
function goAssignment(id: number) {
  router.push(`/assignments/${id}`)
}
function goBatch() {
  // 录入入口就是成绩矩阵：列头菜单有「全部标记为已交」+ 四态批量标记，
  // 键盘 1-4 设状态、↑/↓ 换学生——不需要单独的快速录入页。
  router.push('/grades')
}
</script>

<template>
  <div class="hw">
    <header class="page-head">
      <div>
        <h1>交作业情况图谱</h1>
        <p class="sub">行=学生，列=作业。一眼看出谁频繁缺交、哪天全班交得差。</p>
      </div>
      <button class="btn btn-primary" @click="goBatch">去成绩矩阵录入</button>
    </header>

    <div v-if="loading" class="empty-state">加载中…</div>
    <template v-else-if="students.length && cols.length">
      <!-- 预警区 -->
      <section v-if="missingAlerts.length || declining.length" class="alert-strip">
        <div v-if="missingAlerts.length" class="alert-block">
          <div class="alert-title">⚠️ 连续缺交 ≥2 次</div>
          <div class="alert-items">
            <button v-for="a in missingAlerts" :key="a.id" class="alert-item" @click="goStudent(a.id)">
              {{ a.name }} · 连续 {{ a.streak }} 次
            </button>
          </div>
        </div>
        <div v-if="declining.length" class="alert-block">
          <div class="alert-title">📉 按时率下滑 ≥20%</div>
          <div class="alert-items">
            <button v-for="d in declining" :key="d.id" class="alert-item" @click="goStudent(d.id)">
              {{ d.name }} · {{ d.from }}% → {{ d.to }}%
            </button>
          </div>
        </div>
      </section>

      <!-- 热力图 -->
      <div class="grid-wrap">
        <table class="heat-table">
          <thead>
            <tr>
              <th class="th-student">学生</th>
              <th
                v-for="(a, ci) in cols"
                :key="a.id"
                :class="colClass(colMissing[ci])"
                :title="`${a.date} ${a.title}｜缺交 ${colMissing[ci]} 人`"
                @click="goAssignment(a.id)"
              >
                <div class="th-date">{{ a.date.slice(5) }}</div>
                <div class="th-title">{{ a.title }}</div>
              </th>
              <th class="th-sum">按时率</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="r in rows" :key="r.id" :class="{ 'row-bad': r.missing >= 3 }">
              <td class="td-student" @click="goStudent(r.id)">
                <span class="stu-name">{{ r.name }}</span>
                <span class="stu-miss" v-if="r.missing">缺{{ r.missing }}</span>
              </td>
              <td
                v-for="a in cols"
                :key="a.id"
                :class="[statusOf(r.id, a.id) ? STATUS[statusOf(r.id, a.id)!].cls : 'st-none']"
                :title="`${r.name} · ${a.date} ${a.title} · ${statusOf(r.id, a.id) ? STATUS[statusOf(r.id, a.id)!].label : '未录入'}`"
                @click="goAssignment(a.id)"
              >
                {{ statusOf(r.id, a.id) ? STATUS[statusOf(r.id, a.id)!].mark : '·' }}
              </td>
              <td class="td-sum" :class="r.onTimePct < 60 ? 'sum-bad' : r.onTimePct < 85 ? 'sum-warn' : 'sum-ok'">
                {{ r.onTimePct }}%
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <div class="legend">
        <span><i class="sw st-ontime">✓</i> 按时（已交）</span>
        <span><i class="sw st-late">!</i> 迟交（补交）</span>
        <span><i class="sw st-missing">✕</i> 缺交（未交）</span>
        <span><i class="sw st-excused">–</i> 豁免（免做）</span>
        <span><i class="sw st-none">·</i> 未录入</span>
      </div>
      <p class="note">整列标红 = 那天缺交 ≥30%；左侧「缺N」= 该生缺交次数。数据与成绩矩阵、学期报告共用同一份提交记录。</p>
    </template>
    <div v-else class="empty-state">还没有学生或作业数据。先到「班级与学生」导入名单、到「作业列表」添加作业。</div>
  </div>
</template>

<style scoped>
.hw { padding: 16px; }
.page-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 14px; }
.page-head h1 { margin: 0; font-size: 18px; font-weight: 600; }
.sub { margin: 4px 0 0; color: var(--muted); font-size: 12px; }
.btn { padding: 8px 14px; border-radius: 8px; border: 1px solid var(--border); background: var(--panel-2); color: var(--text); cursor: pointer; font-size: 13px; }
.btn-primary { background: #4090ff; border-color: #4090ff; color: #fff; }
.empty-state { padding: 40px; text-align: center; color: var(--muted); }
.alert-strip { display: flex; flex-wrap: wrap; gap: 12px; margin-bottom: 14px; }
.alert-block { flex: 1; min-width: 260px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 10px; background: var(--panel); }
.alert-title { font-size: 12px; font-weight: 600; margin-bottom: 6px; color: var(--level-warn); }
.alert-items { display: flex; flex-wrap: wrap; gap: 6px; }
.alert-item { padding: 3px 8px; border: 1px solid var(--border); border-radius: 6px; background: var(--panel-2); color: var(--text); font-size: 12px; cursor: pointer; }
.alert-item:hover { border-color: #4090ff; }
.grid-wrap { overflow: auto; max-height: 70vh; border: 1px solid var(--border); border-radius: 10px; }
.heat-table { border-collapse: collapse; font-size: 12px; width: 100%; }
.heat-table th, .heat-table td { border: 1px solid var(--border); padding: 0; text-align: center; }
.th-student, .td-student { position: sticky; left: 0; z-index: 2; background: var(--panel); min-width: 110px; padding: 6px 8px !important; text-align: left !important; cursor: pointer; }
.heat-table thead th { position: sticky; top: 0; z-index: 3; background: var(--panel); min-width: 46px; padding: 4px 2px; cursor: pointer; }
.th-date { color: var(--muted); font-size: 11px; }
.th-title { font-size: 10px; max-width: 70px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; margin: 0 auto; }
.heat-table th.col-warn { background: rgba(255, 209, 102, 0.15); }
.heat-table th.col-bad { background: rgba(255, 92, 92, 0.25); }
.heat-table td:not(.td-student):not(.td-sum) { height: 30px; width: 46px; font-size: 14px; font-weight: 600; cursor: pointer; }
.st-ontime { background: rgba(140, 233, 154, 0.18); color: var(--level-ok); }
.st-late { background: rgba(255, 209, 102, 0.2); color: var(--level-warn); }
.st-missing { background: rgba(255, 92, 92, 0.22); color: var(--level-urgent); }
.st-excused { background: var(--secondary); color: var(--muted-foreground); }
.st-none { color: var(--muted); }
.row-bad .td-student { border-left: 3px solid var(--level-urgent); }
.stu-name { margin-right: 6px; }
.stu-miss { color: var(--level-urgent); font-size: 11px; }
.th-sum, .td-sum { position: sticky; right: 0; z-index: 2; background: var(--panel); min-width: 60px; padding: 6px 4px !important; font-variant-numeric: tabular-nums; }
.sum-ok { color: var(--level-ok); }
.sum-warn { color: var(--level-warn); }
.sum-bad { color: var(--level-urgent); }
.legend { display: flex; flex-wrap: wrap; gap: 14px; margin-top: 10px; font-size: 12px; color: var(--muted); }
.sw { display: inline-flex; align-items: center; justify-content: center; width: 18px; height: 18px; border-radius: 4px; margin-right: 4px; font-style: normal; font-weight: 600; }
.note { margin-top: 10px; font-size: 11px; color: var(--muted); }
</style>
