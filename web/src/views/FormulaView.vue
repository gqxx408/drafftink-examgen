<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { api, type FormulaAsset, type FormulaSlot, type KnowledgeNode } from '../api'

const props = defineProps<{ schoolId: string }>()
const emit = defineEmits<{ toast: [text: string, sub?: string, tone?: string] }>()

const nodes = ref<KnowledgeNode[]>([])
const assets = ref<FormulaAsset[]>([])
const error = ref('')

// OCR 占位槽
const ocrText = ref('已知 $$?$$ 的两根之和，求 $$?$$ 的值')
const sourceImageRef = ref('minio://formula-assets/ocr-sample.png')
const slots = ref<FormulaSlot[]>([])
const slotLatex = ref<Record<string, string>>({})
const assetId = ref('')
const sourceMistakeId = ref('mistake-1')
const svgRef = ref('minio://formula-assets/preview.svg')
const predicted = ref('')
const evaluation = ref<{
  expected: string; predicted: string; exactMatch: boolean; editDistance: number
  tier: 'auto_filled' | 'needs_review' | 'empty'
} | null>(null)
const normalized = ref('')

async function load() {
  error.value = ''
  try {
    const [k, a] = await Promise.all([
      api.knowledge.tree(props.schoolId).catch(() => [] as KnowledgeNode[]),
      api.formula.list(props.schoolId),
    ])
    nodes.value = k
    assets.value = a
  } catch (e) { error.value = (e as Error).message }
}
onMounted(load)
watch(() => props.schoolId, load)

const filledLatex = computed(() => Object.values(slotLatex.value).find(v => v.trim()) ?? '')
const canConfirm = computed(() =>
  !!assetId.value.trim() && !!sourceMistakeId.value.trim() && !!filledLatex.value,
)

async function detectSlots() {
  error.value = ''
  try {
    slots.value = await api.formula.slots(ocrText.value, sourceImageRef.value)
    slotLatex.value = {}
    emit('toast', slots.value.length ? `定位 ${slots.value.length} 个占位槽` : '未发现 $$?$$ 占位', '', slots.value.length ? '' : 'warn')
  } catch (e) { error.value = (e as Error).message }
}

async function normalizeAndEvaluate() {
  error.value = ''
  evaluation.value = null
  if (!filledLatex.value) { error.value = '请先填写至少一个槽位的 LaTeX 真值'; return }
  try {
    normalized.value = (await api.formula.normalize(filledLatex.value)).latex
    if (predicted.value.trim()) {
      evaluation.value = await api.formula.evaluate(normalized.value, predicted.value)
    }
  } catch (e) { error.value = (e as Error).message }
}

async function confirmAsset() {
  error.value = ''
  if (!canConfirm.value) return
  try {
    // reviewed_by 与 content_hash 由服务端按当前登录身份与规范化内容生成。
    const asset = await api.formula.createAsset(props.schoolId, {
      assetId: assetId.value.trim(),
      contentHash: '',
      latex: normalized.value || filledLatex.value,
      svgRef: svgRef.value.trim(),
      sourceMistakeId: sourceMistakeId.value.trim(),
      reviewedBy: '',
    })
    emit('toast', '公式资产已人工确认入库', `${asset.assetId} · ${asset.reviewedBy}`, 'ok')
    assetId.value = ''
    await load()
  } catch (e) { error.value = (e as Error).message }
}

const tierLabel = { auto_filled: '可自动确认（仍需教师确认）', needs_review: '建议核对（ED < 0.1）', empty: '需手动输入或重拍（ED ≥ 0.1）' }
const tierClass = { auto_filled: 'AutoFilled', needs_review: 'NeedsReview', empty: 'Empty' }
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>公式资产</h1><div class="sub">OCR 占位槽 → 人工确认 → 真值入库 · norm_latex 唯一口径 · 未校对禁止入库</div></div>
      <div class="actions"><button class="btn" type="button" @click="load">刷新资产</button></div>
    </div>

    <div class="grid g4">
      <div class="stat"><div class="k">已校对资产</div><div class="v blue">{{ assets.length }}</div><div class="d">schoolId={{ schoolId }}</div></div>
      <div class="stat"><div class="k">评测基线</div><div class="v green">3119</div><div class="d">EM 47.26% / ED&lt;0.1 75.28%</div></div>
      <div class="stat"><div class="k">待填占位槽</div><div class="v amber">{{ slots.length }}</div><div class="d">OCR 只产 $$?$$ 占位</div></div>
      <div class="stat"><div class="k">知识点节点</div><div class="v violet">{{ nodes.length }}</div><div class="d">与蓝图 path 同源</div></div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g2" style="margin-top:16px">
      <div>
        <div class="card">
          <div class="card-head"><h2>OCR 占位槽与人工校对</h2><span class="hint">find_formula_slots · 不猜 LaTeX</span></div>
          <div class="field"><label>来源图引用<input v-model="sourceImageRef" class="inp mono" placeholder="minio://img/a.png" /></label></div>
          <div class="field"><label>OCR 草稿（含 $$?$$）<textarea v-model="ocrText" rows="3" class="mono"></textarea></label></div>
          <button class="btn sm" type="button" @click="detectSlots">定位占位槽</button>

          <template v-if="slots.length">
            <div class="divider"></div>
            <div class="tiny muted" style="margin-bottom:8px">逐槽填写人工真值（占位本身不是真值）</div>
            <div v-for="s in slots" :key="s.slotId" class="field">
              <label><span class="tag amber">{{ s.slotId }}</span> <span class="mono">{{ s.placeholder }}</span></label>
              <input v-model="slotLatex[s.slotId]" class="inp mono" :placeholder="`人工确认 ${s.slotId} 的 LaTeX`" />
            </div>
            <div class="grid g2">
              <div class="field"><label>归一化结果<input :value="normalized || filledLatex" class="inp mono" readonly /></label></div>
              <div class="field"><label>对照真值（可选）<input v-model="predicted" class="inp mono" placeholder="用于三档判定" /></label></div>
            </div>
            <button class="btn sm primary" type="button" :disabled="!filledLatex" @click="normalizeAndEvaluate">归一化 / 判定</button>
            <div v-if="evaluation" class="grid g3" style="margin-top:10px">
              <div class="stat"><div class="k">档位</div><div style="margin-top:6px"><span class="state-chip" :class="tierClass[evaluation.tier]">{{ tierLabel[evaluation.tier] }}</span></div></div>
              <div class="stat"><div class="k">EM</div><div class="v green">{{ evaluation.exactMatch ? '1' : '0' }}</div></div>
              <div class="stat"><div class="k">ED</div><div class="v amber">{{ evaluation.editDistance.toFixed(4) }}</div></div>
            </div>
          </template>
        </div>

        <div class="card">
          <div class="card-head"><h3>人工确认入库</h3><span class="hint">reviewed_by 与哈希由服务端生成</span></div>
          <div class="grid g2">
            <div class="field"><label>assetId<input v-model="assetId" class="inp mono" placeholder="FA-0001" /></label></div>
            <div class="field"><label>sourceMistakeId<input v-model="sourceMistakeId" class="inp mono" /></label></div>
          </div>
          <div class="field"><label>svgRef<input v-model="svgRef" class="inp mono" /></label></div>
          <div class="notice"><b>硬闸门</b>：OCR 占位 <code>$$?$$</code>、空 <code>reviewed_by</code> 或空内容哈希在 API 与存储层 CHECK 双重拒绝；服务端用当前登录 actor.id 与规范化内容 SHA-256 生成审核元数据，不接受前端占位值。</div>
          <button class="btn primary" style="margin-top:10px" type="button" :disabled="!canConfirm" @click="confirmAsset">确认并入库</button>
        </div>
      </div>

      <div class="card">
        <div class="card-head"><h2>已校对 FormulaAsset 列表</h2><span class="hint">按 reviewed_at 倒序</span></div>
        <div v-if="!assets.length" class="empty">暂无已校对资产，左侧填写真值后确认入库</div>
        <div v-for="a in assets" :key="a.assetId" class="item-card">
          <div class="row1">
            <span class="qid">{{ a.assetId }}</span>
            <span class="tag green">已校对</span>
            <span class="tag">by {{ a.reviewedBy }}</span>
          </div>
          <div class="formula-box" style="margin:6px 0"><code class="mono tiny">{{ a.latex }}</code></div>
          <div class="meta">
            <span class="tag">hash {{ a.contentHash.slice(0, 12) }}</span>
            <span class="tiny muted">来源 {{ a.sourceMistakeId }}</span>
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
