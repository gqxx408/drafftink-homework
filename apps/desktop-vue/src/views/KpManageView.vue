<script setup lang="ts">
// 知识点管理页：每科目一棵树，深度不限（章 → 节 → 考点 → …）。
// 后端 list_knowledge_points 已按 DFS 序输出并带 depth，这里照序平铺 + 缩进即可。
// 只做 查 / 建 / 删 三件事（重命名/移动是 non-goal，出现真实需求再加）。
// 删除守卫在后端：有错题/掌握度/复习记录或子节点时拒绝——前端只负责把错误原样转述。
import { nextTick, onMounted, ref, watch } from 'vue'
import { createKnowledgePoint, deleteKnowledgePoint, listKnowledgePoints } from '@/api'
import { SUBJECTS, type KnowledgePointDto } from '@/types'

const subject = ref('数学')
const kps = ref<KnowledgePointDto[]>([])
const loading = ref(false)
const errorMsg = ref('')

// ── 新建 ──
const newParentId = ref<number | null>(null)
const newName = ref('')
const creating = ref(false)
const formMsg = ref('')

async function load() {
  loading.value = true
  errorMsg.value = ''
  try {
    kps.value = await listKnowledgePoints(subject.value)
  } catch (e) {
    errorMsg.value = String(e)
  } finally {
    loading.value = false
  }
}

async function create() {
  formMsg.value = ''
  creating.value = true
  try {
    await createKnowledgePoint(subject.value, newParentId.value, newName.value)
    newName.value = ''
    await load()
  } catch (e) {
    formMsg.value = String(e)
  } finally {
    creating.value = false
  }
}

// ── 行内「＋」新建：点击某行的加号，直接在该节点下建一个子级 ──
const addingUnder = ref<number | null>(null)
const newChildName = ref('')
const childCreating = ref(false)
const addInputEl = ref<HTMLInputElement | null>(null)

function startAddUnder(k: KnowledgePointDto) {
  addingUnder.value = k.id
  newChildName.value = ''
  // 等输入行渲染出来再聚焦，键盘流：点 ＋ → 直接打字 → 回车
  nextTick(() => addInputEl.value?.focus())
}

function cancelAdd() {
  addingUnder.value = null
  newChildName.value = ''
}

async function submitChild() {
  const parent = addingUnder.value
  const name = newChildName.value.trim()
  if (parent === null || name === '') return
  formMsg.value = ''
  childCreating.value = true
  try {
    await createKnowledgePoint(subject.value, parent, name)
    cancelAdd()
    await load()
    // 建完不关输入行，老师常要一口气录一串考点
    addingUnder.value = parent
    nextTick(() => addInputEl.value?.focus())
  } catch (e) {
    formMsg.value = String(e)
  } finally {
    childCreating.value = false
  }
}

// ── 删除（confirm 只留给不可逆操作；有数据时后端会拒绝，错误原样转述） ──
async function remove(k: KnowledgePointDto) {
  errorMsg.value = ''
  if (!window.confirm(`删除知识点「${k.name}」？此操作不可恢复。`)) return
  try {
    await deleteKnowledgePoint(k.id)
    await load()
  } catch (e) {
    errorMsg.value = String(e)
  }
}

onMounted(load)
watch(subject, load)
</script>

<template>
  <section>
    <div class="head">
      <h2>知识点管理</h2>
      <select v-model="subject" class="sel">
        <option v-for="s in SUBJECTS" :key="s" :value="s">{{ s }}</option>
      </select>
      <span class="muted">章节 → 节 → 考点，层级不限；错题分析、复习调度都按这里建的知识点统计</span>
    </div>

    <p v-if="errorMsg" class="err">{{ errorMsg }}</p>

    <!-- 新建行 -->
    <div class="form">
      <select v-model.number="newParentId" class="ipt">
        <option :value="null">作为章节（无父级）</option>
        <option v-for="k in kps" :key="k.id" :value="k.id">挂在「{{ k.name }}」下</option>
      </select>
      <input
        v-model="newName"
        class="ipt name-input"
        placeholder="知识点名称，如：判别式"
        maxlength="50"
        @keyup.enter="create"
      />
      <button class="primary" :disabled="creating || newName.trim() === ''" @click="create">
        {{ creating ? '创建中…' : '＋ 新建' }}
      </button>
      <span v-if="formMsg" class="form-msg">{{ formMsg }}</span>
    </div>

    <!-- 树列表：后端 DFS 序平铺，按 depth 缩进；每行「＋」= 在该层级下新建子级 -->
    <div v-if="loading" class="skeleton">加载中…</div>
    <div v-else-if="kps.length === 0" class="empty">
      「{{ subject }}」还没有知识点，先建一个章节（如：一元二次方程），再往里挂考点。
    </div>
    <div v-else class="tree">
      <template v-for="k in kps" :key="k.id">
        <div
          class="row"
          :class="{ root: k.depth === 0 }"
          :style="{ paddingLeft: 14 + k.depth * 22 + 'px' }"
        >
          <span class="name">{{ k.depth > 0 ? '├ ' : '' }}{{ k.name }}</span>
          <span class="meta">{{ k.depth === 0 ? '章节' : '考点' }} · #{{ k.id }}</span>
          <span class="ops">
            <button class="ghost add" title="在此层级下新建子级" @click="startAddUnder(k)">＋</button>
            <button class="ghost" @click="remove(k)">删除</button>
          </span>
        </div>
        <!-- 行内新建：出现在该行正下方，缩进 = 子级层；回车创建，Esc 取消 -->
        <div
          v-if="addingUnder === k.id"
          class="row inline-add"
          :style="{ paddingLeft: 14 + (k.depth + 1) * 22 + 'px' }"
        >
          <span class="pfx">└ 新子级</span>
          <input
            ref="addInputEl"
            v-model="newChildName"
            class="ipt grow"
            placeholder="子级名称，回车创建 · Esc 取消"
            maxlength="50"
            @keyup.enter="submitChild"
            @keyup.esc="cancelAdd"
          />
          <button class="primary" :disabled="childCreating || newChildName.trim() === ''" @click="submitChild">
            {{ childCreating ? '创建中…' : '创建' }}
          </button>
          <button class="ghost" @click="cancelAdd">取消</button>
        </div>
      </template>
    </div>
  </section>
</template>

<style scoped>
section {
  max-width: 760px;
}
.head {
  display: flex;
  align-items: center;
  gap: 12px;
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
.sel,
.ipt {
  background: var(--panel-2);
  border: 1px solid var(--border);
  color: var(--text);
  border-radius: 8px;
  padding: 6px 10px;
  font-size: 14px;
}
.name-input {
  width: 260px;
}
.err {
  margin: 0 0 10px;
  color: var(--level-urgent);
  font-size: 13px;
  word-break: break-all;
}
.form {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  padding: 12px 14px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  margin-bottom: 14px;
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
button:hover:not(:disabled) {
  border-color: var(--accent);
}
button:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: #fff;
}
.ghost {
  color: var(--muted);
}
.form-msg {
  font-size: 13px;
  color: var(--muted);
  word-break: break-all;
}
.empty {
  padding: 14px 16px;
  color: var(--muted);
  background: var(--panel);
  border: 1px dashed var(--border);
  border-radius: 10px;
}
.skeleton {
  padding: 14px 16px;
  color: var(--muted);
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
.tree {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.row {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  padding: 6px 14px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
}
.row.root {
  background: var(--panel-2);
  font-weight: 600;
}
.name {
  font-size: 15px;
}
.meta {
  color: var(--muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.ops {
  margin-left: auto;
  display: inline-flex;
  gap: 8px;
}
.add {
  color: var(--accent);
  border-color: var(--border);
  font-weight: 600;
}
.inline-add {
  border-style: dashed;
  gap: 10px;
}
.pfx {
  color: var(--muted);
  font-size: 12px;
  white-space: nowrap;
}
.ipt.grow {
  flex: 1;
  min-width: 160px;
}
</style>
