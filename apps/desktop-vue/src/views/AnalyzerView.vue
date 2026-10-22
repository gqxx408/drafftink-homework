<script setup lang="ts">
// 成绩分析（本地成绩分析仪 G9，源：desktop-homework-ui 设计系统）
// 两个能力：① 选成绩表 → 本地分析 → 另存单文件 HTML 报告（自动存入分析库）；
//           ② 跨考次追踪：已存考次 + 选学生看 T 分数成长曲线（原始分不可比，T 分才可比）。
import { onMounted, ref, watch } from 'vue'
import {
  analyzeGradesToHtml,
  analyzerGrowthCurve,
  analyzerListExams,
  analyzerListStudents,
  revealPath,
} from '@/api'
import type { AnalyzerCurveDto, AnalyzerExamDto, AnalyzerStudentDto } from '@/types'

const running = ref(false)
const resultPath = ref<string | null>(null)
const error = ref('')
const cancelled = ref(false)
const draftNotice = ref(false)

// ── 跨考次追踪 ──
const exams = ref<AnalyzerExamDto[]>([])
const students = ref<AnalyzerStudentDto[]>([])
const selectedCode = ref('')
const curve = ref<AnalyzerCurveDto | null>(null)
const curveLoading = ref(false)
const curveError = ref('')
const dbReady = ref(false)

async function run() {
  running.value = true
  error.value = ''
  resultPath.value = null
  cancelled.value = false
  draftNotice.value = false
  try {
    const p = await analyzeGradesToHtml()
    if (p == null) {
      cancelled.value = true
    } else {
      resultPath.value = p
      // 本次分析已自动入分析库 → 刷新考次/学生，方便接着看曲线
      await loadTracking()
    }
  } catch (e) {
    const msg = (e as Error).message ?? String(e)
    error.value = msg
    draftNotice.value = msg.includes('.grade.json') && msg.includes('?')
  } finally {
    running.value = false
  }
}

async function reveal() {
  if (resultPath.value) await revealPath(resultPath.value)
}

async function loadTracking() {
  try {
    const [ex, st] = await Promise.all([analyzerListExams(), analyzerListStudents()])
    exams.value = ex
    students.value = st
    dbReady.value = true
    // 默认选第一个有考次的学生，让面板非空
    if (!selectedCode.value && st.length > 0) selectedCode.value = st[0].code
  } catch {
    dbReady.value = false // 浏览器预览模式 / 分析库暂不可用
  }
}

async function loadCurve() {
  if (!selectedCode.value) return
  curveLoading.value = true
  curveError.value = ''
  try {
    curve.value = await analyzerGrowthCurve(selectedCode.value)
  } catch (e) {
    curve.value = null
    curveError.value = (e as Error).message ?? String(e)
  } finally {
    curveLoading.value = false
  }
}

watch(selectedCode, loadCurve)
onMounted(loadTracking)
</script>

<template>
  <div class="hw">
    <header class="page-header">
      <div class="page-title-group">
        <h1 class="page-title">成绩分析</h1>
        <p class="page-subtitle">读取阅卷系统导出的成绩表，本地计算全套教育测量指标</p>
      </div>
    </header>

    <div class="card intro">
      <h2 class="card-title">能回答三个问题</h2>
      <ul class="points">
        <li><b>这份卷子靠不靠谱</b> —— 信度 α / KR-20、难度-区分度散点、干扰项分析（揪出凑数选项）</li>
        <li><b>学生哪里不会</b> —— S-P 表六区诊断：A' 粗心型、C' 学习异常型（只看总分看不出来）</li>
        <li><b>下一步该做什么</b> —— 每道题给出处置建议；负区分度（疑答案错）单列强警报</li>
      </ul>
      <p class="note">
        产物是一份<b>单文件 HTML 报告</b>：样式与图表全部内嵌、不访问网络，可直接发给同事或拷 U 盘。
        全部计算在本机完成，<b>数据不出本地</b>。每次分析会自动存入本地分析库，供下方跨考次追踪。
      </p>
      <p class="note">
        指标可信度自动标注：实考 n&lt;30 的题只呈现不下结论；n&lt;100 标注「初步结果」。
        及格/良好/优秀线为政策值，HTML 报告头部会注明所用阈值。
      </p>
      <button class="btn btn-primary" :disabled="running" @click="run">
        {{ running ? '分析中…' : '选择成绩表并生成报告' }}
      </button>
      <span v-if="cancelled" class="hint">已取消</span>
    </div>

    <div v-if="resultPath" class="card ok-card">
      <div class="ok-line">✅ 已生成：<span class="mono">{{ resultPath }}</span></div>
      <div class="ok-actions">
        <button class="btn btn-secondary" @click="reveal">在资源管理器中显示</button>
      </div>
      <p class="note">报告默认不含全班排名；如需排名请改用命令行（ga analyze --show-ranking），导出文件会自动加注记。</p>
    </div>

    <div v-if="error" class="card err-card">
      <div class="err-line">⚠ {{ error }}</div>
      <p v-if="draftNotice" class="note">
        首次使用会自动识别列结构并在成绩表旁写出 <b>.grade.json</b> 草稿：
        用文本编辑器打开，把每道客观题的 answer 从 "?" 改成正确选项、核对分值与 full_score，
        然后再点一次上面按钮即可。
      </p>
    </div>

    <!-- ── 跨考次追踪（数据来自 data/analyzer.db）── -->
    <div class="card">
      <h2 class="card-title">跨考次追踪</h2>
      <template v-if="dbReady">
        <div v-if="exams.length === 0" class="note">
          分析库还是空的——生成一次报告后，这里会出现考次列表和成长曲线。
        </div>
        <template v-else>
          <div class="exam-chips">
            <span v-for="e in exams" :key="e.id" class="exam-chip">
              {{ e.name }} · {{ e.date }} · {{ e.n }} 人
            </span>
          </div>
          <div class="curve-bar">
            <label class="curve-lbl">学生</label>
            <select v-model="selectedCode" class="curve-sel">
              <option v-for="s in students" :key="s.code" :value="s.code">
                {{ s.code }}{{ s.name ? ` ${s.name}` : '' }}
              </option>
            </select>
            <span v-if="curveLoading" class="hint">加载中…</span>
          </div>
          <div v-if="curveError" class="err-line">⚠ {{ curveError }}</div>
          <template v-if="curve && curve.points.length > 0">
            <!-- 后端生成的内嵌 SVG（成绩数据本地闭环，无外链） -->
            <div class="curve-svg" v-html="curve.svg"></div>
            <table class="tbl">
              <thead>
                <tr><th>考次</th><th>日期</th><th>原始分</th><th>T 分数</th><th>百分等级 PR</th></tr>
              </thead>
              <tbody>
                <tr v-for="p in curve.points" :key="p.examName">
                  <td>{{ p.examName }}</td>
                  <td>{{ p.date }}</td>
                  <td>{{ p.total.toFixed(1) }}</td>
                  <td>{{ p.tScore == null ? '—' : p.tScore.toFixed(1) }}</td>
                  <td>{{ p.percentile == null ? '—' : p.percentile.toFixed(1) }}</td>
                </tr>
              </tbody>
            </table>
            <p class="note">
              原始分不可比（每次卷子难度不同），<b>T 分数（10Z+50）才是可比的进步尺</b>——
              原始分持平而 T 分下降 = 全班在进步、自己在掉队。
            </p>
          </template>
        </template>
      </template>
      <p v-else class="note">跨考次追踪需要桌面端运行（浏览器预览不可用）。</p>
    </div>
  </div>
</template>

<style scoped>
.intro .points {
  margin: 8px 0;
  padding-left: 20px;
}
.intro .points li {
  margin: 6px 0;
  font-size: 13px;
}
.note {
  font-size: 12px;
  color: var(--muted);
  line-height: 1.7;
  margin: 8px 0;
}
.intro .btn {
  margin-top: 8px;
}
.hint {
  margin-left: 10px;
  font-size: 12px;
  color: var(--muted);
}
.ok-card {
  border-color: rgba(140, 233, 154, 0.4);
}
.ok-line {
  font-size: 13px;
  margin-bottom: 10px;
}
.ok-actions {
  margin-bottom: 6px;
}
.err-card {
  border-color: rgba(255, 92, 92, 0.4);
}
.err-line {
  font-size: 13px;
  color: var(--level-urgent);
  white-space: pre-wrap;
}
.mono {
  font-variant-numeric: tabular-nums;
}
.exam-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 12px;
}
.exam-chip {
  font-size: 12px;
  padding: 4px 10px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--panel-2);
}
.curve-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 12px;
}
.curve-lbl {
  font-size: 13px;
  color: var(--muted);
}
.curve-sel {
  background: var(--panel-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 6px 10px;
  font-size: 13px;
  font-family: inherit;
}
.curve-svg {
  margin-bottom: 12px;
}
.curve-svg :deep(svg) {
  width: 100%;
  height: auto;
  display: block;
}
</style>
