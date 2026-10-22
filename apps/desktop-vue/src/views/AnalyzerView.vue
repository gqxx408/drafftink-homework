<script setup lang="ts">
// 成绩分析（本地成绩分析仪 G9 切片，源：desktop-homework-ui 设计系统）
// 流程：选阅卷系统导出的成绩表 → 本地分析 → 另存为单文件 HTML 报告（零外链可分发）。
// 隐私默认最严格：不含全班排名；首次使用自动写列映射草稿（.grade.json），答案需补填。
import { ref } from 'vue'
import { analyzeGradesToHtml, revealPath } from '@/api'

const running = ref(false)
const resultPath = ref<string | null>(null)
const error = ref('')
const cancelled = ref(false)
const draftNotice = ref(false)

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
      // 后端校验失败时错误里会带草稿路径——这里无法区分，靠 error 文本自说明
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
        全部计算在本机完成，<b>数据不出本地</b>。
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
</style>
