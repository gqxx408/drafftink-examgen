<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type KnowledgeNode } from '../api'

const props = defineProps<{ schoolId: string }>()
const emit = defineEmits<{ toast: [text: string, sub?: string, tone?: string] }>()

const nodes = ref<KnowledgeNode[]>([])
const latex = ref('')
const predicted = ref('')
const normalized = ref('')
const evaluation = ref<{
  expected: string; predicted: string; exactMatch: boolean; editDistance: number
  tier: 'auto_filled' | 'needs_review' | 'empty'
} | null>(null)
const assetId = ref('')
const asset = ref<{ assetId: string; contentHash: string; latex: string; svgRef: string; reviewedBy: string } | null>(null)
const error = ref('')

onMounted(async () => {
  try { nodes.value = await api.knowledge.tree(props.schoolId) } catch { /* 知识点树非本页必需 */ }
})

async function normalize() {
  error.value = ''
  try { normalized.value = (await api.formula.normalize(latex.value)).latex }
  catch (e) { error.value = (e as Error).message }
}

async function evaluate() {
  error.value = ''; evaluation.value = null
  try {
    evaluation.value = await api.formula.evaluate(normalized.value || latex.value, predicted.value)
    emit('toast', '判定完成', `tier=${evaluation.value.tier} · ED=${evaluation.value.editDistance.toFixed(4)}`)
  } catch (e) { error.value = (e as Error).message }
}

async function confirmAsset() {
  error.value = ''
  if (!assetId.value.trim() || !normalized.value) { error.value = '请填写 assetId 并完成归一化'; return }
  try {
    asset.value = await api.formula.createAsset(props.schoolId, {
      assetId: assetId.value.trim(),
      contentHash: 'sha256:pending',
      latex: normalized.value,
      svgRef: '',
      sourceMistakeId: '',
      reviewedBy: 'teacher',
    })
    emit('toast', '公式资产已入库', asset.value.assetId, 'ok')
  } catch (e) { error.value = (e as Error).message }
}

async function loadAsset() {
  error.value = ''
  try { asset.value = await api.formula.getAsset(assetId.value.trim(), props.schoolId) }
  catch (e) { error.value = (e as Error).message }
}

const tierLabel = { auto_filled: '可自动确认（仍需教师确认）', needs_review: '建议核对（ED < 0.1）', empty: '需手动输入或重拍（ED ≥ 0.1）' }
const tierClass = { auto_filled: 'AutoFilled', needs_review: 'NeedsReview', empty: 'Empty' }
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>公式资产</h1><div class="sub">LaTeX → MathML · 三态判定 · 未校对禁止入库硬闸门 · norm_latex 唯一口径</div></div>
      <div class="actions"><button class="btn" type="button" @click="loadAsset" :disabled="!assetId">读取资产</button></div>
    </div>

    <div class="grid g4">
      <div class="stat"><div class="k">评测基线</div><div class="v blue">3119</div><div class="d">formula_eval_baseline.jsonl</div></div>
      <div class="stat"><div class="k">EM</div><div class="v green">47.26%</div><div class="d">容差 0.01 复现</div></div>
      <div class="stat"><div class="k">ED &lt; 0.1</div><div class="v amber">75.28%</div><div class="d">预览式确认覆盖</div></div>
      <div class="stat"><div class="k">知识点节点</div><div class="v violet">{{ nodes.length }}</div><div class="d">与蓝图 path 同源</div></div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g2" style="margin-top:16px">
      <div>
        <div class="card">
          <div class="card-head"><h2>归一化与三档判定</h2><span class="hint">drafftink-contracts::norm_latex</span></div>
          <div class="field"><label>OCR 结果 / LaTeX<input v-model="latex" class="inp mono" placeholder="\frac{1}{2}" /></label></div>
          <button class="btn sm" type="button" @click="normalize">归一化</button>
          <div v-if="normalized" style="margin-top:12px">
            <div class="tiny muted">归一化结果</div>
            <div class="formula-box"><code class="mono">{{ normalized }}</code></div>
          </div>
          <div class="divider"></div>
          <div class="field"><label>预期真值（对照）<input v-model="predicted" class="inp mono" placeholder="对照 LaTeX" /></label></div>
          <button class="btn primary sm" type="button" :disabled="!latex" @click="evaluate">判定</button>
          <div v-if="evaluation" class="grid g3" style="margin-top:14px">
            <div class="stat"><div class="k">档位</div><div style="margin-top:8px"><span class="state-chip" :class="tierClass[evaluation.tier]">{{ tierLabel[evaluation.tier] }}</span></div></div>
            <div class="stat"><div class="k">EM</div><div class="v green">{{ evaluation.exactMatch ? '1' : '0' }}</div></div>
            <div class="stat"><div class="k">ED</div><div class="v amber">{{ evaluation.editDistance.toFixed(4) }}</div></div>
          </div>
        </div>
      </div>

      <div>
        <div class="card">
          <div class="card-head"><h2>资产详情</h2><span class="hint">未校对资产不可入库</span></div>
          <div class="field"><label>assetId<input v-model="assetId" class="inp mono" placeholder="FA-0001" /></label></div>
          <div v-if="!asset" class="empty">读取或确认一条 FormulaAsset 后在此展示</div>
          <template v-else>
            <div class="kv">
              <div class="k">asset_id</div><div class="v">{{ asset.assetId }}</div>
              <div class="k">content_hash</div><div class="v">{{ asset.contentHash }}</div>
              <div class="k">reviewed_by</div><div class="v">{{ asset.reviewedBy }}</div>
            </div>
            <div class="formula-box"><code class="mono tiny">{{ asset.latex }}</code></div>
          </template>
          <div class="divider"></div>
          <div class="card-head"><h3>人工确认入库</h3></div>
          <div class="notice"><b>硬闸门</b>：OCR 只产 <code>$$?$$</code> 占位；没有 <code>reviewed_by</code> 的资产在 API 与存储层 CHECK 双重拒绝。</div>
          <button class="btn primary" style="margin-top:10px" type="button" :disabled="!normalized || !assetId.trim()" @click="confirmAsset">确认并入库</button>
        </div>
      </div>
    </div>
  </section>
</template>
