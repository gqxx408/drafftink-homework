<script setup lang="ts">
/**
 * 产品互联面板（P2 / P3）：
 * - P2：按 examgen paperId/commit/sid + capability 把指定 commit 的题目拉入本地题库。
 * - P3：从本地题库出 HomeworkPackage → 投递/复制给 quickmark 阅卷 → 粘贴 ExchangeResultPackage 回传。
 * 仅 C/S 模式（配置 HUB_API_URL 并登录）可用；错误由后端直出。
 */
import { onMounted, ref } from 'vue'
import {
  exchangeBuildPackage,
  exchangeDispatch,
  exchangeIngestResults,
  importExamgenRef,
  itembankListItems,
} from '@/api'
import { store } from '@/store'

interface LocalItem {
  id: number
  stem: string
  qtype: string
  score: number
  examgen_item_id: string | null
  examgen_commit: string | null
}

const items = ref<LocalItem[]>([])
const selectedIds = ref<number[]>([])
const loadErr = ref('')

// P2 导入
const paperId = ref('')
const commit = ref('')
const sid = ref('')
const capability = ref('')
const importMsg = ref('')
const importErr = ref('')
const importing = ref(false)

// P3 出包
const packageId = ref(crypto.randomUUID?.() ?? `pkg-${Date.now()}`)
const title = ref('课堂作业')
const schoolId = ref('school-1')
const classId = ref('')
const subjectId = ref('Math')
const responsesJson = ref('')
const built = ref<Record<string, unknown> | null>(null)
const buildMsg = ref('')
const buildErr = ref('')
const building = ref(false)

// P3 投递 quickmark（可选）
const quickmarkUrl = ref('http://127.0.0.1:8083')
const quickmarkToken = ref('')
const dispatchMsg = ref('')

// P3 回传结果
const resultJson = ref('')
const ingestMsg = ref('')
const ingestErr = ref('')
const ingesting = ref(false)

async function loadItems() {
  loadErr.value = ''
  try {
    items.value = (await itembankListItems()) as LocalItem[]
  } catch (e) {
    loadErr.value = String(e)
  }
}

function toggleItem(id: number) {
  const idx = selectedIds.value.indexOf(id)
  if (idx >= 0) selectedIds.value.splice(idx, 1)
  else selectedIds.value.push(id)
}

async function doImport() {
  importMsg.value = ''
  importErr.value = ''
  importing.value = true
  try {
    const res = await importExamgenRef({
      paperId: paperId.value.trim(),
      commit: commit.value.trim(),
      sid: sid.value.trim(),
      capability: capability.value.trim(),
    })
    importMsg.value = `导入完成：${JSON.stringify(res)}`
    await loadItems()
  } catch (e) {
    importErr.value = String(e)
  } finally {
    importing.value = false
  }
}

async function doBuild() {
  buildMsg.value = ''
  buildErr.value = ''
  if (!selectedIds.value.length) {
    buildErr.value = '请先勾选本地题目'
    return
  }
  let responses: unknown[] = []
  if (responsesJson.value.trim()) {
    try {
      responses = JSON.parse(responsesJson.value) as unknown[]
    } catch (e) {
      buildErr.value = `responses JSON 解析失败：${String(e)}`
      return
    }
  }
  building.value = true
  try {
    built.value = (await exchangeBuildPackage({
      packageId: packageId.value,
      title: title.value,
      schoolId: schoolId.value,
      classId: classId.value || String(store.classId || 'class-A'),
      subjectId: subjectId.value,
      itemIds: selectedIds.value,
      responses,
    })) as Record<string, unknown>
    buildMsg.value = `已生成 HomeworkPackage（${selectedIds.value.length} 题）`
  } catch (e) {
    buildErr.value = String(e)
  } finally {
    building.value = false
  }
}

async function copyBuilt() {
  if (!built.value) return
  try {
    await navigator.clipboard?.writeText(JSON.stringify(built.value, null, 2))
    buildMsg.value = '交换包 JSON 已复制，可粘贴到 quickmark「交换包互联」'
  } catch {
    buildMsg.value = '复制失败，请在下方手动选中 JSON'
  }
}

async function doDispatch() {
  if (!built.value) return
  dispatchMsg.value = ''
  try {
    const res = await exchangeDispatch(built.value, quickmarkUrl.value, quickmarkToken.value)
    resultJson.value = JSON.stringify(res, null, 2)
    dispatchMsg.value = 'quickmark 已收包阅卷；回传结果包已填入下方输入框，点击「回传结果」落库'
  } catch (e) {
    dispatchMsg.value = `投递失败：${String(e)}`
  }
}

async function doIngest() {
  ingestMsg.value = ''
  ingestErr.value = ''
  let parsed: unknown
  try {
    parsed = JSON.parse(resultJson.value)
  } catch (e) {
    ingestErr.value = `JSON 解析失败：${String(e)}`
    return
  }
  ingesting.value = true
  try {
    const res = await exchangeIngestResults(parsed)
    ingestMsg.value = `回传完成：${JSON.stringify(res)}`
  } catch (e) {
    ingestErr.value = String(e)
  } finally {
    ingesting.value = false
  }
}

onMounted(() => {
  classId.value = String(store.classId || 'class-A')
  void loadItems()
})
</script>

<template>
  <div class="integration">
    <div class="integration-head">
      <h2>产品互联（P2 题库引用 / P3 交换包）</h2>
      <button class="btn btn-secondary" type="button" @click="loadItems">刷新本地题库</button>
    </div>
    <p class="sub">需 C/S 模式（配置 <code>HUB_API_URL</code> 并登录服务端账号）。单机模式仅本地运行，不参与跨产品链路。</p>
    <p v-if="loadErr" class="text-error">{{ loadErr }}</p>

    <div class="card">
      <h3>① P2 · 按引用从 examgen 拉题入库</h3>
      <p class="sub">用 examgen 试卷卡三元组 + 其签发的 <code>sharing</code> capability，按指定 commit 拉题落到本地 <code>item</code> 表，带 <code>examgen_item_id / examgen_commit</code> 引用。</p>
      <div class="grid">
        <label>paperId <input v-model="paperId" placeholder="paper-1" /></label>
        <label>commit <input v-model="commit" placeholder="commit hash" /></label>
        <label>sid <input v-model="sid" placeholder="短引用" /></label>
        <label>capability <input v-model="capability" placeholder="eyJ..." /></label>
      </div>
      <div class="bar">
        <button class="btn btn-primary" type="button" :disabled="importing" @click="doImport">
          {{ importing ? '导入中…' : '拉题入库' }}
        </button>
      </div>
      <p v-if="importMsg" class="ok">{{ importMsg }}</p>
      <p v-if="importErr" class="text-error">{{ importErr }}</p>
    </div>

    <div class="card">
      <h3>② P3 · 交换包出包（HomeworkPackage）</h3>
      <p class="sub">勾选本地题目（含 P2 引用）出包；名册由中枢按 classId 从服务端档案自动取。</p>
      <div class="item-list">
        <label v-for="it in items" :key="it.id" class="item-row">
          <input type="checkbox" :checked="selectedIds.includes(it.id)" @change="toggleItem(it.id)" />
          <span class="mono">#{{ it.id }}</span>
          <span class="stem">{{ it.stem }}</span>
          <span class="tag">{{ it.qtype }} · {{ it.score }}分</span>
          <span class="mono ref">{{ it.examgen_item_id ? `${it.examgen_item_id}@${it.examgen_commit}` : '本地题' }}</span>
        </label>
        <p v-if="!items.length" class="sub">本地题库为空：可先用上方 P2 导入，或直接在 quickmark 使用已有名册。</p>
      </div>
      <div class="grid">
        <label>packageId <input v-model="packageId" /></label>
        <label>标题 <input v-model="title" /></label>
        <label>schoolId <input v-model="schoolId" /></label>
        <label>classId <input v-model="classId" /></label>
        <label>subjectId <input v-model="subjectId" /></label>
      </div>
      <label class="full">预填作答 responses JSON（可选，留空由 quickmark 阅卷）<textarea v-model="responsesJson" rows="3" placeholder='[{"studentNo":"...","answers":[...]}]'></textarea></label>
      <div class="bar">
        <button class="btn btn-primary" type="button" :disabled="building" @click="doBuild">
          {{ building ? '出包中…' : '生成交换包' }}
        </button>
        <button v-if="built" class="btn btn-secondary" type="button" @click="copyBuilt">复制 JSON</button>
      </div>
      <p v-if="buildMsg" class="ok">{{ buildMsg }}</p>
      <p v-if="buildErr" class="text-error">{{ buildErr }}</p>
      <details v-if="built" class="json-box">
        <summary>查看 HomeworkPackage JSON</summary>
        <pre>{{ JSON.stringify(built, null, 2) }}</pre>
      </details>

      <div v-if="built" class="dispatch">
        <h4>可选：直接投递到 quickmark</h4>
        <div class="grid">
          <label>quickmark 地址 <input v-model="quickmarkUrl" placeholder="http://127.0.0.1:8083" /></label>
          <label>aud=quickmark token <input v-model="quickmarkToken" placeholder="eyJ..." /></label>
        </div>
        <div class="bar">
          <button class="btn btn-secondary" type="button" @click="doDispatch">投递并取回传结果</button>
        </div>
        <p v-if="dispatchMsg" class="sub">{{ dispatchMsg }}</p>
      </div>
    </div>

    <div class="card">
      <h3>③ P3 · 接收回传结果（ExchangeResultPackage）</h3>
      <p class="sub">粘贴 quickmark「交换包互联」复制的回传结果 JSON，按 <code>packageId</code> 幂等写入学生成绩与预警。</p>
      <textarea v-model="resultJson" rows="5" placeholder='{ "packageId": "...", "students": [...], "questionStats": [...] }'></textarea>
      <div class="bar">
        <button class="btn btn-primary" type="button" :disabled="ingesting" @click="doIngest">
          {{ ingesting ? '回传中…' : '回传结果' }}
        </button>
      </div>
      <p v-if="ingestMsg" class="ok">{{ ingestMsg }}</p>
      <p v-if="ingestErr" class="text-error">{{ ingestErr }}</p>
    </div>
  </div>
</template>

<style scoped>
.integration { padding: 16px 20px; }
.integration-head { display: flex; justify-content: space-between; align-items: center; gap: 12px; }
.integration h2 { margin: 0; font-size: 18px; }
.integration h3 { margin: 0 0 6px; font-size: 15px; }
.integration h4 { margin: 12px 0 6px; font-size: 13px; }
.card { border: 1px solid var(--hw-line, #d9dee5); border-radius: 10px; padding: 14px 16px; margin-top: 14px; background: var(--hw-surface, #fff); }
.sub { color: var(--hw-text-2, #677); font-size: 12px; margin: 4px 0 10px; }
.ok { color: var(--hw-level-good, #1a7f48); font-size: 12px; }
.text-error { color: var(--hw-level-urgent, #c62828); font-size: 12px; }
.grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 8px; margin: 8px 0; }
.grid label, label.full { display: flex; flex-direction: column; gap: 4px; font-size: 12px; }
.full { margin: 8px 0; }
input, textarea { border: 1px solid var(--hw-line, #d9dee5); border-radius: 6px; padding: 5px 8px; font: inherit; font-size: 12px; }
.bar { display: flex; gap: 8px; margin-top: 10px; }
.item-list { max-height: 220px; overflow: auto; border: 1px solid var(--hw-line, #d9dee5); border-radius: 8px; padding: 6px; margin: 8px 0; }
.item-row { display: flex; gap: 8px; align-items: center; padding: 4px; font-size: 12px; cursor: pointer; }
.item-row .stem { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.item-row .ref { color: var(--hw-text-2, #677); font-size: 11px; max-width: 180px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tag { font-size: 11px; padding: 1px 6px; border-radius: 4px; background: var(--hw-bg-2, #eef1f5); }
.mono { font-family: monospace; }
.dispatch { margin-top: 12px; padding-top: 8px; border-top: 1px dashed var(--hw-line, #d9dee5); }
.json-box { margin-top: 10px; font-size: 12px; }
.json-box pre { max-height: 220px; overflow: auto; background: var(--hw-bg-2, #f4f6f8); padding: 8px; border-radius: 6px; }
</style>
