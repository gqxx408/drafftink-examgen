<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import {
  api,
  getToken,
  type Blueprint,
  type ExportQuestion,
  type ItemType,
  type KnowledgeNode,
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
const knowledgeNodes = ref<KnowledgeNode[]>([])
const candidates = ref<{
  total: number
  byKnowledge: Record<string, number>
  byDifficulty: Record<string, number>
  byType: Record<string, number>
} | null>(null)
const diagnoseReasons = ref<string[]>([])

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
const typeCount = ref(5)
const typeToAdd = ref<ItemType>('choice')
let timer: number | undefined

const TYPES: { key: ItemType; label: string }[] = [
  { key: 'choice', label: '单选' }, { key: 'fill', label: '填空' },
  { key: 'essay', label: '解答' }, { key: 'judgment', label: '判断' },
  { key: 'short_answer', label: '简答' },
]

const canGenerate = computed(() => !!blueprint.value.repoId && blueprint.value.totalScore > 0 && !busy.value)
const diffSum = computed(() => blueprint.value.difficultyMix.easy + blueprint.value.difficultyMix.medium + blueprint.value.difficultyMix.hard)
const typeSum = computed(() => blueprint.value.typeQuotas.reduce((a, q) => a + q.count, 0))
const quotaSum = computed(() => blueprint.value.knowledgeQuotas.reduce((a, q) => a + q.count, 0))

/** 与 domain::matches_path 同口径：精确或子路径匹配 */
function availableFor(path: string): number {
  if (!candidates.value) return 0
  const counts = candidates.value.byKnowledge
  return Object.entries(counts)
    .filter(([p]) => p === path || p.startsWith(`${path}/`))
    .reduce((sum, [, n]) => sum + n, 0)
}

async function load() {
  error.value = ''
  try {
    const [r, k] = await Promise.all([
      api.repos.list(props.schoolId),
      api.knowledge.tree(props.schoolId).catch(() => [] as KnowledgeNode[]),
    ])
    repos.value = r
    knowledgeNodes.value = k
    if (r.length) {
      blueprint.value.repoId = r[0]!.repoId
      blueprint.value.refName = r[0]!.defaultBranch
      await loadCandidates()
    }
  } catch (e) { error.value = (e as Error).message }
}
onMounted(load)

async function loadCandidates() {
  if (!blueprint.value.repoId) return
  diagnoseReasons.value = []
  try {
    candidates.value = await api.candidates(blueprint.value.repoId, props.schoolId, blueprint.value.refName)
  } catch (e) { error.value = (e as Error).message }
}
watch(() => [blueprint.value.repoId, blueprint.value.refName, props.schoolId], () => { void loadCandidates() })

async function diagnose() {
  error.value = ''; diagnoseReasons.value = []
  try {
    blueprint.value.schoolId = props.schoolId
    const r = await api.papers.diagnose(blueprint.value)
    diagnoseReasons.value = r.reasons
    emit('toast', r.reasons.length ? `发现 ${r.reasons.length} 项缺口` : '蓝图候选充足', '', r.reasons.length ? 'warn' : 'ok')
  } catch (e) { error.value = (e as Error).message }
}

function addQuota() {
  const path = quotaPath.value.trim()
  if (!path) return
  const existing = blueprint.value.knowledgeQuotas.find(q => q.path === path)
  if (existing) existing.count = Number(quotaCount.value) || 1
  else blueprint.value.knowledgeQuotas.push({ path, count: Number(quotaCount.value) || 1 })
  quotaPath.value = ''
  quotaCount.value = 1
}
function removeQuota(i: number) { blueprint.value.knowledgeQuotas.splice(i, 1) }
function addType() {
  const n = Number(typeCount.value) || 1
  const existing = blueprint.value.typeQuotas.find(q => q.itemType === typeToAdd.value)
  if (existing) existing.count += n
  else blueprint.value.typeQuotas.push({ itemType: typeToAdd.value, count: n })
}
function removeType(i: number) { blueprint.value.typeQuotas.splice(i, 1) }

async function generate() {
  error.value = ''; diagnoseReasons.value = []; plan.value = null; published.value = null
  previewQuestions.value = []; busy.value = true
  try {
    blueprint.value.schoolId = props.schoolId
    task.value = await api.papers.generate({ blueprint: blueprint.value })
    emit('toast', '约束求解已启动', `任务 ${task.value.taskId}`)
    poll()
  } catch (e) {
    error.value = (e as Error).message; busy.value = false
    if ((e as { code?: string }).code === 'E_ITEM_BLUEPRINT_INFEASIBLE') await diagnose()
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
        plan.value = t.plan; busy.value = false; stopTimer()
        await loadPreview()
        emit('toast', '求解完成', `${t.plan.items.length} 题 · fitness ${t.plan.fitness.toFixed(4)}`, 'ok')
      } else if (t.status === 'cancelled' || t.status === 'failed') {
        busy.value = false; stopTimer()
        error.value = t.errorCode ?? `任务${t.status}`
        if (t.errorCode === 'E_ITEM_BLUEPRINT_INFEASIBLE') await diagnose()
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

function swapCandidate(stableId: string) {
  const replacement = window.prompt('输入替换题的 stableId（需同知识点桶、同难度、同题型）')
  if (replacement?.trim()) refine({ op: 'swap', stableId, replacement: replacement.trim() })
}
function rescorePrompt(stableId: string, current: number) {
  const v = window.prompt('新分值', String(current))
  if (v && Number.isFinite(Number(v))) refine({ op: 'rescore', stableId, score: Number(v) })
}
function move(i: number, delta: number) {
  if (!plan.value) return
  const order = plan.value.items.map(it => it.stableId)
  const j = i + delta
  if (j < 0 || j >= order.length) return
  ;[order[i], order[j]] = [order[j]!, order[i]!]
  refine({ op: 'reorder', order })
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
      <div class="stat"><div class="k">候选池</div><div class="v blue">{{ candidates?.total ?? '—' }}</div><div class="d">ref={{ blueprint.refName }} · 内容寻址</div></div>
      <div class="stat"><div class="k">题数 / 总分</div><div class="v green">{{ plan?.items.length ?? '—' }}</div><div class="d">{{ plan ? `${plan.coverage.totalScore} 分 · ${plan.coverage.estimatedMinutes} 分钟` : '尚未求解' }}</div></div>
      <div class="stat"><div class="k">方案适应度</div><div class="v amber">{{ plan ? plan.fitness.toFixed(3) : '—' }}</div><div class="d">越低越贴合蓝图</div></div>
      <div class="stat"><div class="k">任务状态</div><div class="v violet" style="font-size:17px">{{ task?.status ?? 'idle' }}</div><div class="d">{{ task ? `progress ${task.progress}%` : '等待提交' }}</div></div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>
    <div v-if="diagnoseReasons.length" class="notice" style="margin-top:12px">
      <b>蓝图缺口诊断</b>
      <div v-for="(r, i) in diagnoseReasons" :key="i">· {{ r }}</div>
    </div>

    <div class="grid g2" style="margin-top:16px; grid-template-columns: minmax(0,1fr) minmax(0,1.15fr)">
      <div>
        <div class="card">
          <div class="card-head"><h2>约束条件</h2><span class="hint">PaperService 约束求解器</span>
            <div class="right"><button class="btn sm" type="button" @click="diagnose">诊断缺口</button></div>
          </div>
          <div class="field"><label>题库<select v-model="blueprint.repoId"><option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}（{{ r.repoId }}）</option></select></label></div>
          <div class="grid g3">
            <div class="field"><label>ref <input v-model="blueprint.refName" class="inp" /></label></div>
            <div class="field"><label>seed <input v-model.number="blueprint.seed" class="inp" type="number" /></label></div>
            <div class="field"><label>总分 <input v-model.number="blueprint.totalScore" class="inp" type="number" /></label></div>
          </div>
          <div class="field"><label>考试时长(分) <input v-model.number="blueprint.maxMinutes" class="inp" type="number" /></label></div>

          <div class="divider"></div>
          <div class="tiny muted" style="margin-bottom:8px">知识点配额（从知识点树点选；候选数按同口径统计）</div>
          <div class="bar" style="height:auto">
            <select v-model="quotaPath" style="flex:1;min-width:160px">
              <option value="" disabled>选择知识点路径…</option>
              <option v-for="n in knowledgeNodes" :key="n.nodeId" :value="n.path">{{ n.label }}（{{ n.path }}）</option>
            </select>
            <input v-model.number="quotaCount" class="inp" style="width:66px" type="number" min="1" />
            <button class="btn sm" type="button" @click="addQuota">添加</button>
          </div>
          <input v-model="quotaPath" class="inp" style="margin-top:6px" placeholder="或直接输入 path，如 数学/一元二次方程" />
          <table class="tbl" style="margin-top:10px">
            <thead><tr><th>知识点 path</th><th>候选</th><th>需选</th><th></th></tr></thead>
            <tbody>
              <tr v-for="(q, i) in blueprint.knowledgeQuotas" :key="q.path">
                <td class="tiny">{{ q.path }}</td>
                <td class="num" :style="availableFor(q.path) < q.count ? 'color:var(--danger)' : 'color:var(--ok)'">
                  {{ availableFor(q.path) }}<span class="tiny muted"> / {{ q.count }}</span>
                </td>
                <td><input v-model.number="q.count" class="inp" style="width:56px" type="number" min="1" /></td>
                <td><button class="iconbtn" type="button" @click="removeQuota(i)">×</button></td>
              </tr>
              <tr v-if="!blueprint.knowledgeQuotas.length"><td colspan="4" class="empty">未设知识点配额（将按全池求解）</td></tr>
            </tbody>
          </table>

          <div class="divider"></div>
          <div class="tiny muted" style="margin-bottom:6px">双向细目表 · 三类配额需对齐题量</div>
          <div class="grid g3">
            <div class="stat" style="padding:9px 10px">
              <div class="k">难度配比</div>
              <div class="bar" style="height:auto;display:flex;gap:4px;margin-top:6px">
                <input v-model.number="blueprint.difficultyMix.easy" class="inp" style="width:42px" type="number" min="0" title="易" />
                <input v-model.number="blueprint.difficultyMix.medium" class="inp" style="width:42px" type="number" min="0" title="中" />
                <input v-model.number="blueprint.difficultyMix.hard" class="inp" style="width:42px" type="number" min="0" title="难" />
              </div>
              <div class="d">易/中/难 · 合计 {{ diffSum }}</div>
            </div>
            <div class="stat" style="padding:9px 10px">
              <div class="k">知识点合计</div><div class="v blue" style="font-size:16px">{{ quotaSum }}</div>
              <div class="d">{{ blueprint.knowledgeQuotas.length }} 个知识点</div>
            </div>
            <div class="stat" style="padding:9px 10px">
              <div class="k">题型配额</div><div class="v violet" style="font-size:16px">{{ typeSum }}</div>
              <div class="d">{{ blueprint.typeQuotas.length }} 种题型</div>
            </div>
          </div>
          <div class="bar" style="height:auto;margin-top:8px">
            <select v-model="typeToAdd" style="width:auto;flex:0 0 auto">
              <option v-for="t in TYPES" :key="t.key" :value="t.key">{{ t.label }}</option>
            </select>
            <input v-model.number="typeCount" class="inp" style="width:66px" type="number" min="1" />
            <button class="btn sm" type="button" @click="addType">+ 题型配额</button>
          </div>
          <div v-if="blueprint.typeQuotas.length" style="margin-top:8px">
            <span v-for="(q, i) in blueprint.typeQuotas" :key="i" class="tag violet" style="margin:0 5px 5px 0">
              {{ TYPES.find(t => t.key === q.itemType)?.label ?? q.itemType }} × {{ q.count }}
              <button class="iconbtn" style="margin-left:4px" type="button" @click="removeType(i)">×</button>
            </span>
          </div>
          <div class="notice blue" style="margin-top:10px"><b>可复现</b>：同一 blueprint + 同一 seed 得到同一方案；候选不足时点「诊断缺口」查看具体原因。</div>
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
                  <button class="iconbtn" title="重抽" type="button" @click="refine({ op: 'reroll', stableId: it.stableId, seed: plan!.seed + 1 + i })">↻</button>
                  <button class="iconbtn" title="换题（同桶同难度同题型）" type="button" @click="swapCandidate(it.stableId)">⇄</button>
                  <button class="iconbtn" :class="{ on: it.locked }" title="锁定" type="button" @click="refine({ op: 'lock', stableId: it.stableId, locked: !it.locked })">⚲</button>
                  <button class="iconbtn" title="上移" type="button" @click="move(i, -1)">↑</button>
                  <button class="iconbtn" title="下移" type="button" @click="move(i, 1)">↓</button>
                  <button class="iconbtn" title="改分" type="button" @click="rescorePrompt(it.stableId, it.score)">分</button>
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
