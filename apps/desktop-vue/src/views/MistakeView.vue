<script setup lang="ts">
// 错题分析页（UI 规范 4.5 + 4.4，一屏三层）：
//   L1 结论层：今日复习 N 条 / 系统性薄弱 K 个知识点 —— 数字开场，不用图表。
//   L2 行动层：复习队列按学生分组手风琴，每条 ✓通过 / ✗未通过，勾完自动收起。
//   L3 明细层：学生掌握画像（kp 树 + 级别徽章 + 错因标签）与批量补标录入，默认收起。
// 语义色只走 --level-* / --cause-* 变量；组件不硬编码颜色（UI 规范第七节）。
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  addWrongQuestion,
  getReviewQueue,
  getStudentMastery,
  listAssignments,
  listKnowledgePoints,
  listStudents,
  recordRedo,
} from '@/api'
import { store } from '@/store'
import CauseTag from '@/components/CauseTag.vue'
import LevelBadge from '@/components/LevelBadge.vue'
import {
  CAUSE_OPTIONS,
  type KnowledgePointDto,
  type KpMasteryView,
  type ReviewItem,
  type StudentDto,
} from '@/types'

const queue = ref<ReviewItem[]>([])
const students = ref<StudentDto[]>([])
const loading = ref(false)
const errorMsg = ref('')
const doneFlash = ref('')

// ── 手风琴：展开的学生集合；勾完一条后该生队列空了就自动收起 ──
const expanded = ref<Set<number>>(new Set())
function toggle(sid: number) {
  const next = new Set(expanded.value)
  next.has(sid) ? next.delete(sid) : next.add(sid)
  expanded.value = next
}

const byStudent = computed(() => {
  const map = new Map<number, ReviewItem[]>()
  for (const r of queue.value) {
    const arr = map.get(r.studentId) ?? []
    arr.push(r)
    map.set(r.studentId, arr)
  }
  return map
})

const overdueCount = computed(() => queue.value.length)
const systemicCount = ref(0)

async function load() {
  if (store.classId === 0) return
  loading.value = true
  errorMsg.value = ''
  // 队列与学生名单各自独立加载：一边失败不拖死另一边（失败保留旧数据，不清空界面）。
  try {
    queue.value = await getReviewQueue(store.classId)
  } catch (e) {
    errorMsg.value = `复习队列加载失败：${e}`
  }
  try {
    students.value = await listStudents(store.classId)
  } catch (e) {
    errorMsg.value = `${errorMsg.value}学生名单加载失败：${e}`.trim()
  }
  loading.value = false
}

/** 每个学生今日待复习条数（直接从队列统计，不用额外请求）。 */
const pendingByStudent = computed(() => {
  const map = new Map<number, number>()
  for (const r of queue.value) {
    map.set(r.studentId, (map.get(r.studentId) ?? 0) + 1)
  }
  return map
})

/** 通过/未通过后就地刷新那一条：出队的直接从列表拿掉，不整页刷新。 */
async function redo(item: ReviewItem, passed: boolean) {
  try {
    const res = await recordRedo(item.reviewId, passed)
    queue.value = queue.value.filter((r) => r.reviewId !== item.reviewId)
    doneFlash.value = res.graduated
      ? `${item.studentName} · ${item.kpName} 已毕业出队 🎉`
      : `${item.studentName} · 下次复习 ${res.dueAt}（间隔 ${res.intervalDays} 天）`
    const rest = byStudent.value.get(item.studentId) ?? []
    const remaining = rest.filter((r) => r.reviewId !== item.reviewId)
    if (remaining.length === 0) toggle(item.studentId) // 勾完自动收起（UI 规范 4.5）
  } catch (e) {
    errorMsg.value = String(e)
  }
}

// ── 班级学生（自动显示，点行下钻画像） ──
const studentsSorted = computed(() =>
  [...students.value].sort((a, b) => a.studentNumber.localeCompare(b.studentNumber)),
)

/** 点学生行里的「补标」：预填该生并展开表单，少点一次下拉。 */
function openFormFor(sid: number) {
  form.value.studentId = sid
  if (!formOpen.value) openForm()
}

// ── L3：学生掌握画像 ──
const detailOpen = ref(false)
const detailStudentId = ref(0)
const mastery = ref<KpMasteryView[]>([])
const masteryLoading = ref(false)

const detailStudent = computed(
  () => students.value.find((s) => s.id === detailStudentId.value) ?? null,
)

async function openDetail(sid: number) {
  detailOpen.value = true
  detailStudentId.value = sid
  masteryLoading.value = true
  try {
    mastery.value = await getStudentMastery(sid, '数学')
    systemicCount.value = mastery.value.filter((m) => m.isSystemic).length
  } catch (e) {
    errorMsg.value = String(e)
  } finally {
    masteryLoading.value = false
  }
}

// ── L3：批量补标录入（UI 规范 4.3「批量补标去错题页」） ──
const formOpen = ref(false)
const assignments = ref<{ id: number; title: string }[]>([])
const form = ref({ studentId: 0, assignmentId: 0, kpId: 0, cause: 'careless', scoreLost: 0 })
const formMsg = ref('')

// 知识点下拉：管理页建的「章节→考点」树，父在前、子缩进，label 带 id 方便对账
const kpOptions = ref<KnowledgePointDto[]>([])

async function openForm() {
  formOpen.value = !formOpen.value
  if (!formOpen.value) return
  const needAssignments = assignments.value.length === 0
  const needKps = kpOptions.value.length === 0
  try {
    const [asg, kps] = await Promise.all([
      needAssignments ? listAssignments(store.classId) : Promise.resolve(null),
      needKps ? listKnowledgePoints('数学') : Promise.resolve(null),
    ])
    if (asg) {
      assignments.value = asg.map((a) => ({ id: a.id, title: `${a.date} ${a.title}` }))
      if (assignments.value[0]) form.value.assignmentId = assignments.value[0].id
    }
    if (kps) {
      kpOptions.value = kps
      // 默认选第一个叶考点（若只有章节则选章节），避免误提交 kpId=0
      const firstLeaf = kps.find((k) => k.parentId !== null) ?? kps[0]
      if (firstLeaf) form.value.kpId = firstLeaf.id
    }
  } catch (e) {
    errorMsg.value = String(e)
  }
}

async function submit() {
  formMsg.value = ''
  try {
    await addWrongQuestion(
      form.value.studentId,
      form.value.assignmentId,
      form.value.kpId,
      form.value.cause,
      form.value.scoreLost,
    )
    formMsg.value = '已录入：掌握度已更新，错题明进复习队列。'
    await load()
  } catch (e) {
    formMsg.value = String(e)
  }
}

// 路由对象：热力图点格子带 ?student=id 过来，onMounted 时自动展开该生画像
const route = useRoute()
const router = useRouter()

onMounted(async () => {
  await load()
  const sid = Number(route.query.student)
  if (sid > 0) openDetail(sid)
})
watch(() => store.classId, load)
</script>

<template>
  <section>
    <h2>错题分析</h2>

    <!-- L1 结论层：数字开场 -->
    <div class="l1">
      <div class="stat">
        <span class="num" :class="{ urgent: overdueCount > 0 }">{{ overdueCount }}</span>
        <span class="cap">今日待复习</span>
      </div>
      <div class="stat">
        <span class="num" :class="{ urgent: systemicCount > 0 }">{{ systemicCount }}</span>
        <span class="cap">系统性薄弱知识点</span>
      </div>
      <div class="stat hint">
        <span class="num">数学</span>
        <span class="cap">当前科目画像</span>
      </div>
      <button class="heatmap-entry" title="整班 × 知识点的掌握度矩阵（doc 3.4 教学盲区）" @click="router.push('/heatmap')">
        📊 班级热力图
      </button>
    </div>
    <p v-if="doneFlash" class="flash">{{ doneFlash }}</p>
    <p v-if="errorMsg" class="err">{{ errorMsg }}</p>

    <!-- L2 行动层：复习队列手风琴 -->
    <h3>今日复习队列</h3>
    <div v-if="loading" class="skeleton">加载中…</div>
    <div v-else-if="overdueCount === 0" class="empty">
      今天没有要重做的错题，真好。 <button @click="openForm">补标错题</button>
    </div>
    <div v-else class="accordion">
      <div v-for="[sid, items] in byStudent" :key="sid" class="stu-group">
        <button class="stu-head" @click="toggle(sid)">
          <span class="stu-name">{{ items[0]?.studentName ?? `#${sid}` }}</span>
          <span class="count">{{ items.length }} 条</span>
          <span class="tri">{{ expanded.has(sid) ? '▾' : '▸' }}</span>
        </button>
        <div v-if="expanded.has(sid)" class="stu-body">
          <div v-for="item in items" :key="item.reviewId" class="review-row">
            <CauseTag :cause="item.errorCause" short />
            <span class="kp">{{ item.kpName }}</span>
            <span class="meta">
              {{ item.dueAt }} 到期 · 已 {{ item.streak }} 连过
              <span v-if="item.questionHash" class="hash">#{{ item.questionHash.slice(0, 8) }}</span>
            </span>
            <span class="actions">
              <button class="pass" title="重做通过：间隔放大" @click="redo(item, true)">✓ 通过</button>
              <button class="fail" title="没做出来：间隔归零" @click="redo(item, false)">✗ 未通过</button>
              <button class="ghost" @click="openDetail(sid)">画像</button>
            </span>
          </div>
        </div>
      </div>
    </div>

    <!-- 班级学生：自动显示，一行一生，点「画像」下钻 -->
    <h3>班级学生</h3>
    <div v-if="students.length === 0 && !loading" class="empty">
      该班还没有学生名单，先去「班级」页导入。
    </div>
    <div v-else class="stu-list">
      <div v-for="s in studentsSorted" :key="s.id" class="stu-row" @click="openDetail(s.id)">
        <span class="stu-name">{{ s.name }}</span>
        <span class="stu-no">{{ s.studentNumber }}</span>
        <span v-if="pendingByStudent.get(s.id)" class="due-badge due">
          今日待复习 {{ pendingByStudent.get(s.id) }}
        </span>
        <span v-else class="due-badge none">无待复习</span>
        <span class="row-actions" @click.stop>
          <button class="ghost" @click="openDetail(s.id)">画像</button>
          <button class="ghost" @click="openFormFor(s.id)">补标</button>
        </span>
      </div>
    </div>

    <!-- L3 明细层：批量补标（默认收起） -->
    <div class="fold-head">
      <button class="ghost" @click="openForm">{{ formOpen ? '收起' : '批量补标错题' }}</button>
    </div>
    <div v-if="formOpen" class="form">
      <select v-model.number="form.studentId" class="ipt">
        <option :value="0" disabled>选学生</option>
        <option v-for="s in students" :key="s.id" :value="s.id">{{ s.name }}（{{ s.studentNumber }}）</option>
      </select>
      <select v-model.number="form.assignmentId" class="ipt">
        <option v-for="a in assignments" :key="a.id" :value="a.id">{{ a.title }}</option>
      </select>
      <select v-model.number="form.kpId" class="ipt kp-input" title="知识点（去「知识点」页维护，层级不限）">
        <option v-if="kpOptions.length === 0" :value="0" disabled>（还没有知识点，先去「知识点」页建）</option>
        <option v-for="k in kpOptions" :key="k.id" :value="k.id">
          {{ '　'.repeat(k.depth) }}{{ k.depth > 0 ? '├ ' : '' }}{{ k.name }}（#{{ k.id }}）
        </option>
      </select>
      <span class="pills">
        <button
          v-for="c in CAUSE_OPTIONS"
          :key="c.value"
          class="pill"
          :class="{ active: form.cause === c.value }"
          :title="c.label"
          @click="form.cause = c.value"
        >
          {{ c.short }}
        </button>
      </span>
      <input v-model.number="form.scoreLost" type="number" min="0" step="0.5" class="ipt small" title="失分" />
      <button class="primary" :disabled="form.studentId === 0 || form.kpId === 0" @click="submit">录入</button>
      <span v-if="formMsg" class="form-msg">{{ formMsg }}</span>
    </div>

    <!-- L3 明细层：学生掌握画像（默认收起，点击下钻） -->
    <div v-if="detailOpen" class="detail">
      <div class="detail-head">
        <strong>{{ detailStudent?.name ?? `#${detailStudentId}` }}</strong>
        <span class="muted">数学 · 知识点掌握度（任意层级，父级 = 子级按出题次数自底向上加权）</span>
        <button class="ghost" @click="detailOpen = false">关闭</button>
      </div>
      <div v-if="masteryLoading" class="skeleton">加载中…</div>
      <div v-else-if="mastery.length === 0" class="empty">该生还没有错题记录，先去批改流里点错因。</div>
      <div v-else class="mastery-list">
        <div
          v-for="m in mastery"
          :key="m.kpId"
          class="m-row"
          :class="{ parent: m.depth === 0, systemic: m.isSystemic }"
          :style="{ marginLeft: m.depth * 16 + 'px' }"
        >
          <span class="kp-name">{{ m.kpName }}</span>
          <span class="bar-track">
            <span class="bar" :style="{ width: (m.pMastery * 100).toFixed(0) + '%' }" />
          </span>
          <span class="p-num">{{ (m.pMastery * 100).toFixed(0) }}%</span>
          <LevelBadge :level="m.level" />
          <span v-if="m.isSystemic" class="sys">⚠ 系统性薄弱 · 建议重讲</span>
          <span class="attempts">{{ m.attempts }} 题</span>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
section {
  max-width: 900px;
}
h2 {
  margin: 0 0 12px;
  font-size: 20px;
  font-weight: 600;
}
h3 {
  margin: 20px 0 8px;
  font-size: 15px;
  font-weight: 600;
}
/* L1：数字 + 颜色，不放图表 */
.l1 {
  display: flex;
  gap: 24px;
  padding: 12px 16px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
.stat {
  display: flex;
  align-items: baseline;
  gap: 8px;
}
.stat .num {
  font-size: 26px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}
.stat .num.urgent {
  color: var(--level-urgent);
}
.stat .cap {
  color: var(--muted);
  font-size: 13px;
}
.stat.hint .num {
  font-size: 16px;
}
.heatmap-entry {
  margin-left: auto;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--panel-2);
  color: var(--text);
  padding: 6px 14px;
  cursor: pointer;
  font-size: 13px;
}
.heatmap-entry:hover {
  border-color: var(--accent);
  color: var(--accent);
}
.flash {
  margin: 8px 0 0;
  color: var(--level-ok);
  font-size: 13px;
}
.err {
  margin: 8px 0 0;
  color: var(--level-urgent);
  font-size: 13px;
  word-break: break-all;
}
/* L2：手风琴 */
.accordion {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.stu-group {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  overflow: hidden;
}
.stu-head {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 44px;
  padding: 8px 14px;
  background: transparent;
  border: 0;
  color: var(--text);
  cursor: pointer;
  font-size: 15px;
  text-align: left;
}
.stu-name {
  font-weight: 500;
}
.count {
  color: var(--muted);
  font-size: 13px;
}
.tri {
  margin-left: auto;
  color: var(--muted);
}
.stu-body {
  border-top: 1px solid var(--border);
}
.review-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 9px 14px;
  min-height: 44px;
}
.review-row + .review-row {
  border-top: 1px solid var(--border);
}
.kp {
  font-size: 14px;
}
.meta {
  color: var(--muted);
  font-size: 12px;
}
.hash {
  color: var(--muted);
  opacity: 0.8;
}
.actions {
  margin-left: auto;
  display: inline-flex;
  gap: 8px;
}
button {
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--panel-2);
  color: var(--text);
  padding: 5px 12px;
  cursor: pointer;
  font-size: 13px;
}
button:hover {
  border-color: var(--accent);
}
button:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.pass {
  border-color: var(--level-ok);
  color: var(--level-ok);
}
.fail {
  border-color: var(--level-urgent);
  color: var(--level-urgent);
}
.ghost {
  color: var(--muted);
}
.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: #fff;
}
.empty {
  padding: 14px 16px;
  color: var(--muted);
  background: var(--panel);
  border: 1px dashed var(--border);
  border-radius: 10px;
}
.empty button {
  margin-left: 8px;
}
.skeleton {
  padding: 14px 16px;
  color: var(--muted);
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
/* 班级学生列表：一行一生，44px 行高（UI 规范 3.3） */
.stu-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.stu-row {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  padding: 6px 14px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  cursor: pointer;
}
.stu-row:hover {
  border-color: var(--accent);
}
.stu-name {
  font-size: 16px;
  font-weight: 500;
}
.stu-no {
  color: var(--muted);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
}
.due-badge {
  font-size: 12px;
  padding: 2px 10px;
  border-radius: 999px;
  border: 1px solid var(--border);
  color: var(--muted);
}
.due-badge.due {
  border-color: var(--level-urgent);
  color: var(--level-urgent);
}
.row-actions {
  margin-left: auto;
  display: inline-flex;
  gap: 8px;
}
/* L3：批量补标表单 */
.fold-head {
  margin-top: 16px;
}
.form {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  margin-top: 10px;
  padding: 12px 14px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
.ipt {
  background: var(--panel-2);
  border: 1px solid var(--border);
  color: var(--text);
  border-radius: 8px;
  padding: 6px 10px;
  font-size: 14px;
}
.ipt.small {
  width: 90px;
}
.kp-input {
  width: 100px;
}
.pills {
  display: inline-flex;
  gap: 6px;
}
.pill {
  min-width: 34px;
  padding: 6px 0;
  text-align: center;
}
.pill.active {
  border-color: var(--accent);
  color: var(--accent);
  background: rgba(76, 141, 255, 0.12);
}
.form-msg {
  font-size: 13px;
  color: var(--muted);
  word-break: break-all;
}
/* L3：掌握画像 */
.detail {
  margin-top: 12px;
  padding: 12px 14px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
.detail-head {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 10px;
}
.muted {
  color: var(--muted);
  font-size: 12px;
}
.mastery-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.m-row {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 36px;
  padding: 4px 10px;
  border-left: 3px solid transparent;
}
.m-row.parent {
  background: var(--panel-2);
  border-radius: 8px;
}
.m-row.systemic {
  border-left-color: var(--level-urgent);
}
.kp-name {
  width: 160px;
  font-size: 14px;
}
.bar-track {
  flex: 1;
  height: 8px;
  background: var(--panel-2);
  border-radius: 4px;
  overflow: hidden;
}
.bar {
  display: block;
  height: 100%;
  background: linear-gradient(90deg, var(--panel-2), var(--level-urgent));
  border-radius: 4px;
}
.p-num {
  width: 44px;
  text-align: right;
  font-variant-numeric: tabular-nums;
  font-size: 13px;
}
.sys {
  color: var(--level-urgent);
  font-size: 12px;
}
.attempts {
  width: 48px;
  text-align: right;
  color: var(--muted);
  font-size: 12px;
}
</style>
