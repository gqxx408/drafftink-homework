<script setup lang="ts">
// 班级热力图（doc 3.4 教学盲区检测 + UI 规范 4.4）：
//   行=学生（按学号）、列=知识点，单色渐变（骨架灰→--level-urgent），不用彩虹色。
//   「只看未掌握」默认勾上（p ≥ 0.6 的格子不渲染，聚焦弱项）。
//   tooltip 三层：掌握度 + 错因分布 + 系统性薄弱徽章；点格子下钻学生画像。
//   ECharts 是 canvas，吃不到 CSS 变量——色值一律运行时从 :root 读取，token 仍只有 styles.css 一处。
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import * as echarts from 'echarts/core'
import type { ECElementEvent } from 'echarts/core'
import { HeatmapChart } from 'echarts/charts'
import { GridComponent, TooltipComponent, VisualMapComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import { getClassHeatmap, listClasses } from '@/api'
import { store } from '@/store'
import { SUBJECTS, type ClassHeatmapDto } from '@/types'

echarts.use([HeatmapChart, GridComponent, TooltipComponent, VisualMapComponent, CanvasRenderer])

const router = useRouter()
const subject = ref('数学')
const onlyWeak = ref(true)
const data = ref<ClassHeatmapDto | null>(null)
const loading = ref(false)
const errorMsg = ref('')

const chartEl = ref<HTMLDivElement | null>(null)
let chart: echarts.ECharts | null = null

/** 运行时读 styles.css 的语义色 token（ECharts canvas 读不到 CSS 变量）。 */
function cssVar(name: string, fallback: string): string {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim()
  return v || fallback
}

async function load() {
  if (store.classId === 0) return
  loading.value = true
  errorMsg.value = ''
  try {
    data.value = await getClassHeatmap(store.classId, subject.value)
    render()
  } catch (e) {
    errorMsg.value = String(e)
  } finally {
    loading.value = false
  }
}

function render() {
  if (!chartEl.value) return
  chart ??= echarts.init(chartEl.value)
  const hm = data.value
  if (!hm) return
  const urgent = cssVar('--level-urgent', '#ff5c5c')
  const panel2 = cssVar('--panel-2', '#232733')
  const text = cssVar('--text', '#e6e8ee')
  const muted = cssVar('--muted', '#9aa3b2')
  const border = cssVar('--border', '#2c3140')

  const yLabels = hm.rows.map((r) => `${r.studentNumber} ${r.name}`)
  // 格子：只渲染有值且（未开过滤 或 未掌握）的点；没练过 / 已掌握留空骨架色
  const points: [number, number, number][] = []
  hm.rows.forEach((r, yi) => {
    r.cells.forEach((c, xi) => {
      if (c.pMastery === null) return
      if (onlyWeak.value && c.pMastery >= 0.6) return
      points.push([xi, yi, Math.round(c.pMastery * 1000) / 10])
    })
  })

  chart.setOption({
    tooltip: {
      backgroundColor: cssVar('--panel', '#1c1f26'),
      borderColor: border,
      textStyle: { color: text, fontSize: 13 },
      formatter: (p: { value: [number, number, number] }) => {
        const [xi, yi] = p.value
        const row = hm.rows[yi]
        const cell = row?.cells[xi]
        if (!cell) return ''
        const kp = hm.kpNames[xi]
        const pct = cell.pMastery === null ? '—' : `${Math.round(cell.pMastery * 100)}%`
        const c = cell.causes
        const causeLine = c
          ? `错因 <b>概${c.concept}</b> · <b>算${c.compute}</b> · <b>审${c.read}</b> · <b>粗${c.careless}</b>（共 ${cell.attempts} 题）`
          : '该知识点还没有错题记录'
        const sys = cell.isSystemic
          ? `<div style="color:${cssVar('--level-urgent', '#ff5c5c')};margin-top:4px">⚠ 系统性薄弱 · 建议重讲</div>`
          : ''
        return `<b>${row.name}</b> × ${kp}<br/>掌握度 ${pct}<br/>${causeLine}${sys}`
      },
    },
    grid: { left: 110, right: 24, top: 16, bottom: 40 },
    xAxis: {
      type: 'category',
      data: hm.kpNames,
      // splitArea 的交替底色会让「没数据」看起来像「有数据的灰格」，误导读图，关掉
      splitArea: { show: false },
      axisLabel: {
        color: muted,
        fontSize: 12,
        // 列少水平放（不裁字）；列多才斜着排
        rotate: hm.kpNames.length > 8 ? 30 : 0,
        interval: 0,
      },
      axisLine: { lineStyle: { color: border } },
    },
    yAxis: {
      type: 'category',
      data: yLabels,
      splitArea: { show: false },
      axisLabel: { color: text, fontSize: 13 },
      axisLine: { lineStyle: { color: border } },
    },
    visualMap: {
      min: 0,
      max: 100,
      calculable: false,
      orient: 'horizontal',
      left: 'center',
      bottom: 4,
      text: ['已掌握 100%', '0%'],
      textStyle: { color: muted, fontSize: 12 },
      inRange: { color: [panel2, '#b8544f', urgent] },
    },
    series: [
      {
        type: 'heatmap',
        data: points,
        label: { show: true, color: text, fontSize: 11, formatter: (p: { value: [number, number, number] }) => `${p.value[2]}` },
        itemStyle: { borderColor: border, borderWidth: 1, borderRadius: 3 },
        emphasis: { itemStyle: { shadowBlur: 8, shadowColor: 'rgba(0,0,0,0.5)' } },
      },
    ],
  })
}

function onResize() {
  chart?.resize()
}

/** 点格子 → 下钻学生画像（错题页带 query 自动展开抽屉）。 */
function onClick(params: ECElementEvent) {
  if (params.componentType !== 'series' || !data.value) return
  const v = params.value as [number, number, number] | undefined
  if (!v || v.length < 2) return
  const row = data.value.rows[v[1]]
  if (row) router.push({ path: '/mistakes', query: { student: String(row.studentId) } })
}

onMounted(async () => {
  // 顶栏 ClassSelector 已把默认班级写进 store；这里保证 classes 就绪后加载
  if (store.classes.length === 0) {
    try {
      store.classes = await listClasses()
    } catch {
      /* 班级列表失败不阻塞热力图（store.classId 可能已就绪） */
    }
  }
  await load()
  chart?.on('click', onClick)
  window.addEventListener('resize', onResize)
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', onResize)
  chart?.dispose()
  chart = null
})

watch(subject, load)
watch(onlyWeak, render)
watch(() => store.classId, load)
</script>

<template>
  <section>
    <div class="head">
      <h2>班级热力图</h2>
      <select v-model="subject" class="sel">
        <option v-for="s in SUBJECTS" :key="s" :value="s">{{ s }}</option>
      </select>
      <label class="chk">
        <input v-model="onlyWeak" type="checkbox" />
        只看未掌握（掌握度 &lt; 60%）
      </label>
      <span class="muted">点格子看学生画像 · 单色越红越弱</span>
    </div>

    <p v-if="errorMsg" class="err">{{ errorMsg }}</p>

    <div v-if="loading" class="skeleton">生成热力图…</div>
    <div
      v-else-if="!data || data.rows.length === 0 || data.kpIds.length === 0"
      class="empty"
    >
      这个班还没有掌握度数据——先在批改流里录错因（或错题页补标），热力图才会亮起来。
      <RouterLink class="go" to="/mistakes">去错题页 →</RouterLink>
    </div>
    <div v-else ref="chartEl" class="chart" />
  </section>
</template>

<style scoped>
section {
  height: 100%;
  display: flex;
  flex-direction: column;
}
.head {
  display: flex;
  align-items: center;
  gap: 14px;
  margin-bottom: 12px;
}
h2 {
  margin: 0;
  font-size: 20px;
  font-weight: 600;
}
.muted {
  color: var(--muted);
  font-size: 12px;
}
.sel {
  background: var(--panel-2);
  border: 1px solid var(--border);
  color: var(--text);
  border-radius: 8px;
  padding: 6px 10px;
  font-size: 14px;
}
.chk {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text);
  font-size: 13px;
  cursor: pointer;
}
.chk input {
  accent-color: var(--accent);
}
.err {
  margin: 0 0 10px;
  color: var(--level-urgent);
  font-size: 13px;
  word-break: break-all;
}
.skeleton,
.empty {
  padding: 18px;
  color: var(--muted);
  background: var(--panel);
  border: 1px dashed var(--border);
  border-radius: 10px;
}
.go {
  margin-left: 8px;
  color: var(--accent);
  text-decoration: none;
}
.chart {
  flex: 1;
  min-height: 480px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
</style>
