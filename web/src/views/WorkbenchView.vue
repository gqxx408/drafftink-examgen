<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  api,
  getToken,
  type Blueprint,
  type ExportQuestion,
  type PaperEdition,
  type PaperPlan,
  type PaperRecord,
  type PaperTask,
  type RefineOp,
  type Repo,
} from '../api'

const props = defineProps<{ schoolId: string; query: string }>()
const emit = defineEmits<{ toast: [text: string, sub?: string, tone?: string] }>()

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
const previewQuestions = ref<ExportQuestion[]>([])
const previewEdition = ref<PaperEdition>('student')
const commitHash = ref('')
const error = ref('')
const busy = ref(false)
const quotaPath = ref('')
const quotaCount = ref(1)
let timer: number | undefined

const canGenerate = computed(() => !!blueprint.value.repoId && blueprint.value.totalScore > 0 && !busy.value)

async function load() {
  error.value = ''
  try {
    repos.value = await api.repos.list(props.schoolId)
    if (repos.value.length) blueprint.value.repoId = repos.value[0]!.repoId
  } catch (e) { error.value = (e as Error).message }
}
onMounted(load)

function addQuota() {
  if (!quotaPath.value.trim()) return
  blueprint.value.knowledgeQuotas.push({ path: quotaPath.value.trim(), count: Number(quotaCount.value) || 1 })
  quotaPath.value = ''
  quotaCount.value = 1
}
function removeQuota(i: number) { blueprint.value.knowledgeQuotas.splice(i, 1) }

async function generate() {
  error.value = ''; plan.value = null; published.value = null; busy.value = true
  try {
    blueprint.value.schoolId = props.schoolId
    task.value = await api.papers.generate({ blueprint: blueprint.value })
    emit('toast', '约束求解已启动', `任务 ${task.value.taskId}`)
    poll()
  } catch (e) { error.value = (e as Error).message; busy.value = false }
}

function poll() {
  if (timer) window.clearInterval(timer)
  timer = window.setInterval(async () => {
    if (!task.value) return
    try {
      const t = await api.papers.task(task.value.taskId, props.schoolId)
      task.value = t
      if (t.status === 'completed' && t.plan) {
        plan.value = t.plan; busy.value = false; stopTimer()
        await loadPreview()
        emit('toast', '求解完成', `${t.plan.items.length} 题 · fitness ${t.plan.fitness.toFixed(4)}`, 'ok')
      } else if (t.status === 'cancelled' || t.status === 'failed') {
        busy.value = false; stopTimer()
        error.value = t.errorCode ?? `任务${t.status}`
      }
    } catch (e) { error.value = (e as Error).message; busy.value = false; stopTimer() }
  }, 600)
}
function stopTimer() { if (timer) window.clearInterval(timer); timer = undefined }

async function cancel() {
  if (!task.value) return
  try {
    const r = await api.papers.cancel(task.value.taskId, props.schoolId)
    emit('toast', r.firstCancel ? '任务已取消' : '任务此前已取消', '', 'warn')
    busy.value = false; stopTimer()
  } catch (e) { error.value = (e as Error).message }
}

async function loadPreview() {
  if (!plan.value) { previewQuestions.value = []; return }
  try {
    const r = await api.papers.preview(blueprint.value, plan.value)
    previewQuestions.value = r.questions
  } catch (e) { error.value = (e as Error).message }
}

async function refine(op: RefineOp) {
  if (!plan.value) return
  try {
    plan.value = await api.papers.refine({ blueprint: blueprint.value, plan: plan.value, op })
    await loadPreview()
    emit('toast', '微调完成', 'coverage 与 fitness 已按同一口径重算', 'ok')
  } catch (e) { error.value = (e as Error).message }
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
    emit('toast', '试卷已发布', published.value.paperId, 'ok')
  } catch (e) { error.value = (e as Error).message }
}

async function download(url: string, filename: string) {
  const response = await fetch(url, { headers: { Authorization: `Bearer ${getToken()}` } })
  if (!response.ok) throw new Error(`导出失败（${response.status}）`)
  const a = document.createElement('a')
  a.href = URL.createObjectURL(await response.blob())
  a.download = filename
  a.click()
  URL.revokeObjectURL(a.href)
}

async function exportOdt(edition: PaperEdition = 'student') {
  if (!published.value) return
  try {
    const p = published.value
    await download(await api.papers.exportUrl(p.paperId, props.schoolId, edition),
      edition === 'teacher' ? `${p.paperId}-teacher.odt` : `${p.paperId}.odt`)
    emit('toast', edition === 'teacher' ? '教师版 ODT 已导出' : '学生版 ODT 已导出', p.paperId, 'ok')
  } catch (e) { error.value = (e as Error).message }
}

async function exportSnapshot() {
  if (!published.value) return
  try {
    const p = published.value
    await download(await api.papers.snapshotUrl(p.paperId, props.schoolId), `${p.paperId}.snapshot.json`)
    emit('toast', '试卷快照已导出', '供错题本离线导入', 'ok')
  } catch (e) { error.value = (e as Error).message }
}

function printPaper() { window.print() }

const chain = [
  { t: '约束 DSL', s: '知识点 / 难度 / 分值' },
  { t: 'PaperService', s: '约束求解 + 重采样' },
  { t: '内容寻址', s: 'paper_id + commit' },
  { t: 'item-export', s: '.odt + MathML 直出', hot: true },
  { t: 'verify_odf.py', s: '--require-math 闸门' },
]
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>组卷工作台</h1><div class="sub">约束求解 → 内容寻址定稿 → ODF 直出归档　·　PaperService / merge3 / formula_eval</div></div>
      <div class="actions">
        <button class="btn" type="button" @click="load">刷新题库</button>
        <button class="btn primary" type="button" :disabled="!canGenerate" @click="generate">{{ busy ? '求解中…' : '求解组卷' }}</button>
        <button class="btn" type="button" @click="exportOdt('student')" :disabled="!published">学生版 ODT</button>
        <button class="btn" type="button" @click="exportOdt('teacher')" :disabled="!published">教师版 ODT</button>
        <button class="btn" type="button" @click="exportSnapshot" :disabled="!published">快照 JSON</button>
      </div>
    </div>

    <div class="grid g4">
      <div class="stat"><div class="k">校本题库</div><div class="v blue">{{ repos.length }}</div><div class="d">schoolId={{ schoolId }}</div></div>
      <div class="stat"><div class="k">题数 / 总分</div><div class="v green">{{ plan?.items.length ?? '—' }}</div><div class="d">{{ plan ? `${plan.coverage.totalScore} 分 · ${plan.coverage.estimatedMinutes} 分钟` : '尚未求解' }}</div></div>
      <div class="stat"><div class="k">方案适应度</div><div class="v amber">{{ plan ? plan.fitness.toFixed(3) : '—' }}</div><div class="d">越低越贴合蓝图</div></div>
      <div class="stat"><div class="k">任务状态</div><div class="v violet" style="font-size:17px">{{ task?.status ?? 'idle' }}</div><div class="d">{{ task ? `progress ${task.progress}%` : '等待提交' }}</div></div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g2" style="margin-top:16px; grid-template-columns: minmax(0,1fr) minmax(0,1.15fr)">
      <div>
        <div class="card">
          <div class="card-head"><h2>约束条件</h2><span class="hint">PaperService 约束求解器</span></div>
          <div class="field"><label>题库<select v-model="blueprint.repoId"><option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}（{{ r.repoId }}）</option></select></label></div>
          <div class="grid g2">
            <div class="field"><label>ref <input v-model="blueprint.refName" class="inp" /></label></div>
            <div class="field"><label>seed <input v-model.number="blueprint.seed" class="inp" type="number" /></label></div>
          </div>
          <div class="field"><label>总分 <b>{{ blueprint.totalScore }}</b></label><input type="range" min="40" max="150" step="5" v-model.number="blueprint.totalScore" /></div>
          <div class="field"><label>考试时长(分) <b>{{ blueprint.maxMinutes }}</b></label><input type="range" min="30" max="180" step="10" v-model.number="blueprint.maxMinutes" /></div>
          <div class="grid g3">
            <div class="field"><label>易 <input v-model.number="blueprint.difficultyMix.easy" class="inp" type="number" min="0" /></label></div>
            <div class="field"><label>中 <input v-model.number="blueprint.difficultyMix.medium" class="inp" type="number" min="0" /></label></div>
            <div class="field"><label>难 <input v-model.number="blueprint.difficultyMix.hard" class="inp" type="number" min="0" /></label></div>
          </div>
          <div class="divider"></div>
          <div class="tiny muted" style="margin-bottom:8px">知识点配额（path 与知识点树一致）</div>
          <div class="bar" style="height:auto;background:none;display:flex;gap:8px;flex-wrap:wrap">
            <input v-model="quotaPath" class="inp" style="flex:1;min-width:180px" placeholder="数学/一元二次方程" />
            <input v-model.number="quotaCount" class="inp" style="width:70px" type="number" min="1" />
            <button class="btn sm" type="button" @click="addQuota">添加</button>
          </div>
          <div v-if="blueprint.knowledgeQuotas.length" style="margin-top:10px">
            <span v-for="(q, i) in blueprint.knowledgeQuotas" :key="i" class="tag blue" style="margin:0 5px 5px 0">
              {{ q.path }} × {{ q.count }} <button class="iconbtn" style="margin-left:4px" type="button" @click="removeQuota(i)">×</button>
            </span>
          </div>
          <div class="notice blue" style="margin-top:12px"><b>可复现</b>：同一 blueprint + 同一 seed 得到同一方案；取消走 §4 原子标志 + 检查点终止。</div>
        </div>

        <div class="card">
          <div class="card-head"><h3>生成链路</h3><span class="hint">LibreOffice 不在程序化生成链路内</span></div>
          <div class="chain">
            <template v-for="(n, i) in chain" :key="n.t">
              <div v-if="i" class="arrow">→</div>
              <div class="node" :class="{ hot: n.hot }"><b>{{ n.t }}</b><span>{{ n.s }}</span></div>
            </template>
          </div>
        </div>
      </div>

      <div>
        <div class="card">
          <div class="card-head"><h2>试卷草稿</h2><span class="hint">{{ plan ? `${plan.items.length} 题 · ${plan.coverage.totalScore} 分` : '尚未求解' }}</span>
            <div class="right"><span class="tag green">aud=sharing</span><button v-if="task && !plan" class="btn sm" type="button" @click="cancel">取消任务</button></div>
          </div>
          <div v-if="!plan" class="empty">设置左侧约束后点击「求解组卷」<br><span class="tiny">候选来自内容寻址题库，按 coverage + fitness 求解</span></div>
          <template v-else>
            <div v-for="(it, i) in plan.items" :key="it.stableId" class="item-card" :class="{ locked: it.locked }">
              <div class="row1">
                <span class="qid">{{ String(i + 1).padStart(2, '0') }} · {{ it.stableId.slice(0, 12) }}</span>
                <span class="tag blue">{{ it.knowledgePath }}</span>
                <span class="tag">{{ it.itemType }}</span>
                <span class="tag" :class="it.difficulty === 'hard' ? 'amber' : it.difficulty === 'easy' ? 'green' : ''">{{ it.difficulty }}</span>
                <div class="ops">
                  <button class="iconbtn" title="重抽" type="button" @click="refine({ op: 'reroll', stableId: it.stableId, seed: plan!.seed + 1 })">↻</button>
                  <button class="iconbtn" :class="{ on: it.locked }" title="锁定" type="button" @click="refine({ op: 'lock', stableId: it.stableId, locked: !it.locked })">⚲</button>
                </div>
              </div>
              <div class="meta">
                <span class="tag">{{ it.blobHash.slice(0, 10) }}</span>
                <span class="tiny muted">{{ it.minutes }} 分钟</span>
                <span class="score">{{ it.score }} 分</span>
              </div>
            </div>
            <div class="divider"></div>
            <div class="bar" style="height:auto;display:flex;gap:8px;align-items:center">
              <input v-model="commitHash" class="inp" style="flex:1" placeholder="commit 元数据（留空用 ref 名）" />
              <button class="btn primary sm" type="button" @click="publish">发布试卷</button>
            </div>
            <div v-if="published" class="notice blue" style="margin-top:10px">
              <b>已定稿</b> paper_id={{ published.paperId }} · sid={{ published.sid }} · doc_hash={{ published.docHash.slice(0, 16) }}…
            </div>
          </template>
        </div>
      </div>
    </div>

    <!-- 发布前即可查看卷面，学生版/教师版切换；打印样式可直接另存 PDF -->
    <div class="card print-paper" style="margin-top:16px" v-if="previewQuestions.length">
      <div class="card-head">
        <h2>卷面预览</h2>
        <span class="hint">按同一 plan 从候选池解析，与导出 ODT 同源</span>
        <div class="right">
          <button class="btn sm" :class="{ primary: previewEdition === 'student' }" type="button" @click="previewEdition = 'student'">学生版</button>
          <button class="btn sm" :class="{ primary: previewEdition === 'teacher' }" type="button" @click="previewEdition = 'teacher'">教师版</button>
          <button class="btn sm" type="button" @click="printPaper">打印 / 另存 PDF</button>
        </div>
      </div>
      <div class="paper-wrap">
        <article class="paper">
          <h2>校本题库试卷（{{ previewEdition === 'student' ? '学生版' : '教师版' }}）</h2>
          <div class="paper-sub">paperId: {{ published?.paperId ?? '草稿' }} ｜ commit: {{ commitHash.trim() || blueprint.refName }} ｜ seed: {{ plan?.seed }}</div>
          <div class="paper-line"></div>
          <div v-for="(q, i) in previewQuestions" :key="q.stableId" class="q">
            <span class="qn">{{ i + 1 }}.</span> [{{ q.score }}分] {{ q.stem }}
            <span class="qs">{{ q.minutes }} 分钟</span>
            <div v-if="q.options.length" class="opt"><span v-for="o in q.options" :key="o[0]">{{ o[0] }}．{{ o[1] }}</span></div>
            <div v-if="previewEdition === 'teacher'" class="ans">
              答案：{{ q.answer }}<template v-if="q.analysis"> ｜ 解析：{{ q.analysis }}</template>
            </div>
            <div v-else class="ans" style="background:#fafafa;border-left-color:#ddd;color:#888">
              答：________ ｜ 用时 {{ q.minutes }} 分钟
            </div>
          </div>
          <div class="footer-note">产品侧直出 .odt + MathML · LibreOffice 不进程序化生成链路</div>
        </article>
      </div>
    </div>

    <div class="footer">drafftink-examgen 控制台 · 契约真源 contracts · 信任根 id · 数据由服务端注入</div>
  </section>
</template>
