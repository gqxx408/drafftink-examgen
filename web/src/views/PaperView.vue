<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue'
import {
  api,
  getToken,
  type Blueprint,
  type PaperPlan,
  type PaperRecord,
  type PaperTask,
  type RefineOp,
  type Repo,
} from '../api'

const props = defineProps<{ schoolId: string }>()

const repos = ref<Repo[]>([])
const blueprint = ref<Blueprint>({
  schoolId: props.schoolId,
  repoId: '',
  refName: 'main',
  knowledgeQuotas: [],
  difficultyMix: { easy: 3, medium: 5, hard: 2 },
  typeQuotas: [],
  totalScore: 100,
  maxMinutes: 120,
  exclusions: [],
  seed: 42,
})
const task = ref<PaperTask | null>(null)
const plan = ref<PaperPlan | null>(null)
const published = ref<PaperRecord | null>(null)
const error = ref('')
const info = ref('')
const busy = ref(false)
let timer: number | undefined

const quotaPath = ref('')
const quotaCount = ref(1)
// publish 把 commit 写入 ODF 元数据与试卷记录；默认用 ref 名，可改成具体 commit hash。
const commitHash = ref('')
const canGenerate = computed(
  () => !!blueprint.value.repoId && blueprint.value.totalScore > 0 && !busy.value,
)

async function init() {
  try {
    repos.value = await api.repos.list(props.schoolId)
    if (repos.value.length) blueprint.value.repoId = repos.value[0]!.repoId
  } catch (e) {
    error.value = (e as Error).message
  }
}
init()

function addQuota() {
  if (!quotaPath.value.trim()) return
  blueprint.value.knowledgeQuotas.push({ path: quotaPath.value.trim(), count: Number(quotaCount.value) || 1 })
  quotaPath.value = ''
  quotaCount.value = 1
}

function removeQuota(i: number) {
  blueprint.value.knowledgeQuotas.splice(i, 1)
}

async function generate() {
  error.value = ''
  info.value = ''
  busy.value = true
  plan.value = null
  published.value = null
  try {
    blueprint.value.schoolId = props.schoolId
    task.value = await api.papers.generate({ blueprint: blueprint.value })
    info.value = `任务已提交：${task.value.taskId}`
    poll()
  } catch (e) {
    error.value = (e as Error).message
    busy.value = false
  }
}

function poll() {
  if (timer) window.clearInterval(timer)
  timer = window.setInterval(async () => {
    if (!task.value) return
    try {
      const t = await api.papers.task(task.value.taskId, props.schoolId)
      task.value = t
      if (t.status === 'completed' && t.plan) {
        plan.value = t.plan
        busy.value = false
        stopTimer()
        info.value = '组卷完成'
      } else if (t.status === 'cancelled' || t.status === 'failed') {
        busy.value = false
        stopTimer()
        error.value = t.errorCode ?? `任务${t.status}`
      }
    } catch (e) {
      error.value = (e as Error).message
      busy.value = false
      stopTimer()
    }
  }, 600)
}

function stopTimer() {
  if (timer) window.clearInterval(timer)
  timer = undefined
}
onUnmounted(stopTimer)

async function cancel() {
  if (!task.value) return
  try {
    const r = await api.papers.cancel(task.value.taskId, props.schoolId)
    info.value = r.firstCancel ? '已取消' : '任务此前已取消'
    busy.value = false
    stopTimer()
  } catch (e) {
    error.value = (e as Error).message
  }
}

async function refine(op: RefineOp) {
  if (!plan.value) return
  try {
    plan.value = await api.papers.refine({ blueprint: blueprint.value, plan: plan.value, op })
    info.value = '微调完成，已按同一口径重算 coverage 与 fitness'
  } catch (e) {
    error.value = (e as Error).message
  }
}

function toggleLock(stableId: string, locked: boolean) {
  refine({ op: 'lock', stableId, locked })
}

async function publish() {
  if (!plan.value) return
  error.value = ''
  try {
    published.value = await api.papers.publish({
      schoolId: props.schoolId,
      blueprint: blueprint.value,
      plan: plan.value,
      commitHash: commitHash.value.trim() || blueprint.value.refName,
    })
    info.value = `试卷已发布：${published.value.paperId}`
  } catch (e) {
    error.value = (e as Error).message
  }
}

async function exportOdt() {
  if (!published.value) return
  // 下载的 ODT 带 Bearer 鉴权，fetch 后转 blob 触发下载（window.location 带不上 token）。
  try {
    const url = await api.papers.exportUrl(published.value.paperId, props.schoolId)
    const response = await fetch(url, {
      headers: { Authorization: `Bearer ${getToken()}` },
    })
    if (!response.ok) throw new Error(`导出失败（${response.status}）`)
    const blob = await response.blob()
    const a = document.createElement('a')
    a.href = URL.createObjectURL(blob)
    a.download = `${published.value.paperId}.odt`
    a.click()
    URL.revokeObjectURL(a.href)
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <section>
    <div class="bar"><h2>组卷工作台</h2></div>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="info" class="ok">{{ info }}</p>

    <h3>蓝图（双向细目表）</h3>
    <div class="bar">
      <label>题库
        <select v-model="blueprint.repoId">
          <option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}</option>
        </select>
      </label>
      <label>ref <input v-model="blueprint.refName" /></label>
      <label>总分 <input v-model.number="blueprint.totalScore" type="number" /></label>
      <label>时长(分) <input v-model.number="blueprint.maxMinutes" type="number" /></label>
      <label>seed <input v-model.number="blueprint.seed" type="number" /></label>
    </div>
    <div class="bar">
      <label>易 <input v-model.number="blueprint.difficultyMix.easy" type="number" min="0" /></label>
      <label>中 <input v-model.number="blueprint.difficultyMix.medium" type="number" min="0" /></label>
      <label>难 <input v-model.number="blueprint.difficultyMix.hard" type="number" min="0" /></label>
    </div>
    <div class="bar">
      <label>知识点路径 <input v-model="quotaPath" placeholder="数学/一元二次方程/根的判别式" /></label>
      <label>题数 <input v-model.number="quotaCount" type="number" min="1" /></label>
      <button type="button" @click="addQuota">添加配额</button>
    </div>
    <ul v-if="blueprint.knowledgeQuotas.length" class="quotas">
      <li v-for="(q, i) in blueprint.knowledgeQuotas" :key="i">
        {{ q.path }} × {{ q.count }} <button type="button" @click="removeQuota(i)">移除</button>
      </li>
    </ul>

    <div class="bar">
      <button type="button" :disabled="!canGenerate" @click="generate">生成试卷</button>
      <button v-if="busy && task" type="button" @click="cancel">取消任务</button>
    </div>
    <p v-if="task" class="hint">任务 {{ task.taskId }}：{{ task.status }} {{ task.progress }}%</p>

    <template v-if="plan">
      <h3>方案（fitness {{ plan.fitness.toFixed(4) }} · 预计 {{ plan.coverage.estimatedMinutes }} 分钟 · {{ plan.coverage.totalScore }} 分）</h3>
      <table>
        <thead><tr><th>stableId</th><th>知识点</th><th>难度</th><th>题型</th><th>分值</th><th>锁定</th><th>操作</th></tr></thead>
        <tbody>
          <tr v-for="it in plan.items" :key="it.stableId">
            <td><code>{{ it.stableId }}</code></td>
            <td>{{ it.knowledgePath }}</td>
            <td>{{ it.difficulty }}</td>
            <td>{{ it.itemType }}</td>
            <td>{{ it.score }}</td>
            <td>{{ it.locked ? '是' : '否' }}</td>
            <td class="ops">
              <button type="button" @click="toggleLock(it.stableId, !it.locked)">{{ it.locked ? '解锁' : '锁定' }}</button>
              <button type="button" @click="refine({ op: 'reroll', stableId: it.stableId, seed: plan!.seed + 1 })">重抽</button>
              <button type="button" @click="refine({ op: 'rescore', stableId: it.stableId, score: it.score + 5 })">+5分</button>
            </td>
          </tr>
        </tbody>
      </table>
      <div class="bar">
        <label>commit 元数据 <input v-model="commitHash" placeholder="留空则用 ref 名" /></label>
        <button type="button" @click="publish">发布试卷</button>
        <button v-if="published" type="button" @click="exportOdt">导出 ODT</button>
      </div>
    </template>
  </section>
</template>
