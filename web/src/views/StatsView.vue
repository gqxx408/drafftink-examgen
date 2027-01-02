<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { api, getToken, type ItemStatRecord, type KnowledgeNode, type Repo, type SearchHit } from '../api'

const props = defineProps<{ schoolId: string }>()

const repos = ref<Repo[]>([])
const selected = ref('')
const nodes = ref<KnowledgeNode[]>([])
const hits = ref<SearchHit[]>([])
const selectedPath = ref('')
const subtree = ref<string[]>([])
const ancestors = ref<string[]>([])
const error = ref('')
const itemStats = ref<ItemStatRecord[]>([])
const statError = ref('')

async function loadItemStats() {
  statError.value = ''
  try { itemStats.value = await api.itemStats(props.schoolId) }
  catch (e) { statError.value = (e as Error).message }
}

onMounted(async () => {
  error.value = ''
  try {
    const [r, n] = await Promise.all([api.repos.list(props.schoolId), api.knowledge.tree(props.schoolId)])
    repos.value = r
    nodes.value = n
    if (r.length) { selected.value = r[0]!.repoId; await loadItems() }
  } catch (e) { error.value = (e as Error).message }
  await loadItemStats()
})

watch(() => props.schoolId, () => { void loadItemStats() })

async function loadItems() {
  if (!selected.value) return
  try { hits.value = (await api.items.list(selected.value, props.schoolId, { limit: 100 })).items }
  catch (e) { error.value = (e as Error).message }
}

async function inspect() {
  if (!selectedPath.value) return
  try {
    ;[subtree.value, ancestors.value] = await Promise.all([
      api.knowledge.subtree(props.schoolId, selectedPath.value),
      api.knowledge.ancestors(props.schoolId, selectedPath.value),
    ])
  } catch (e) { error.value = (e as Error).message }
}

// 知识点达成率：按已回流 item_stats 的正确率/区分度均值（真实数据）
const mastery = computed(() => {
  const hitsByStat = new Map(hits.value.map(h => [h.stableId, h]))
  return nodes.value.map(n => {
    const matched = itemStats.value.filter(s => {
      const h = hitsByStat.get(s.stableId)
      return h?.knowledgePoints.some(p => p === n.path || p.startsWith(`${n.path}/`))
    })
    const avg = (fn: (s: ItemStatRecord) => number) =>
      matched.length ? matched.reduce((a, s) => a + fn(s), 0) / matched.length : 0
    return { node: n, count: matched.length, meanP: avg(s => s.correctRate), meanD: avg(s => s.discrimination) }
  })
})
const meanP = computed(() => itemStats.value.length
  ? itemStats.value.reduce((a, s) => a + s.correctRate, 0) / itemStats.value.length : 0)
const meanD = computed(() => itemStats.value.length
  ? itemStats.value.reduce((a, s) => a + s.discrimination, 0) / itemStats.value.length : 0)

async function exportOds() {
  statError.value = ''
  if (!selected.value) { statError.value = '请先选择题库'; return }
  try {
    const url = await api.statsExportUrl(props.schoolId, selected.value)
    const resp = await fetch(url, { headers: { Authorization: `Bearer ${getToken()}` } })
    if (!resp.ok) throw new Error(`导出失败（${resp.status}）`)
    const a = document.createElement('a')
    a.href = URL.createObjectURL(await resp.blob())
    a.download = `stats-${selected.value}.ods`
    a.click()
    URL.revokeObjectURL(a.href)
  } catch (e) { statError.value = (e as Error).message }
}
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>质量分析</h1><div class="sub">知识点达成率与 CTT 统计来自真实题库与 quickmark 阅卷回流 · .ods 多 sheet 产品侧直出</div></div>
      <div class="actions">
        <select v-model="selected" style="width:200px" @change="loadItems"><option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}</option></select>
        <button class="btn primary" type="button" @click="exportOds">导出 .ods 多 sheet</button>
      </div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g4">
      <div class="stat"><div class="k">知识点节点</div><div class="v blue">{{ nodes.length }}</div><div class="d">多级树 · path 分隔</div></div>
      <div class="stat"><div class="k">检索题目</div><div class="v green">{{ hits.length }}</div><div class="d">L2 公开字段</div></div>
      <div class="stat"><div class="k">公式基线</div><div class="v amber">3119</div><div class="d">EM 47.26% / ED&lt;0.1 75.28%</div></div>
      <div class="stat"><div class="k">平均 P / D</div><div class="v violet" style="font-size:17px">{{ (meanP * 100).toFixed(1) }}% / {{ meanD.toFixed(2) }}</div><div class="d">回流 {{ itemStats.length }} 题</div></div>
    </div>

    <div class="grid g2" style="margin-top:16px">
      <div class="card">
          <div class="card-head"><h2>知识点达成率</h2><span class="hint">题数 / 真实正确率 P / 区分度 D</span></div>
          <div v-for="c in mastery" :key="c.node.nodeId" style="margin-bottom:11px">
            <div style="display:flex;justify-content:space-between;font-size:12px;margin-bottom:4px">
              <span>{{ c.node.label }} <span class="tiny muted">{{ c.node.path }}</span></span>
              <span class="mono">{{ c.count }} 题 · P {{ (c.meanP * 100).toFixed(1) }}% · D {{ c.meanD.toFixed(2) }}</span>
            </div>
            <div class="bar"><i :class="c.meanP >= 0.75 ? 'green' : c.count > 0 ? 'amber' : ''" :style="{ width: `${Math.round(c.meanP * 100)}%` }"></i></div>
          </div>
          <div v-if="!mastery.length" class="empty">暂无知识点节点</div>
      </div>

      <div>
        <div class="card">
          <div class="card-head"><h2>知识点树</h2><span class="hint">子树 / 祖先查询</span></div>
          <div class="bar" style="height:auto"><input v-model="selectedPath" class="inp" style="flex:1" placeholder="数学/一元二次方程" /><button class="btn sm" type="button" @click="inspect">查询</button></div>
          <div v-if="subtree.length || ancestors.length" style="margin-top:12px">
            <div class="tiny muted">祖先</div><div><span v-for="p in ancestors" :key="p" class="tag blue" style="margin:0 4px 4px 0">{{ p }}</span></div>
            <div class="tiny muted" style="margin-top:8px">子树</div><div><span v-for="p in subtree" :key="p" class="tag" style="margin:0 4px 4px 0">{{ p }}</span></div>
          </div>
          <table class="tbl" style="margin-top:12px">
            <thead><tr><th>path</th><th>label</th><th>教材版本</th><th>排序</th></tr></thead>
            <tbody><tr v-for="n in nodes" :key="n.nodeId"><td class="mono">{{ n.path }}</td><td>{{ n.label }}</td><td>{{ n.textbookTag ?? '—' }}</td><td class="num">{{ n.sortOrder }}</td></tr></tbody>
          </table>
        </div>

        <div class="card">
          <div class="card-head">
            <h3>质量分回流（CTT · P3）</h3>
            <button class="btn sm" type="button" @click="loadItemStats">刷新</button>
          </div>
          <div class="notice">quickmark 阅卷产生的逐题正确率/区分度经 <code>grade.updated</code> 事件回流写入 <code>item_stats</code>；质量分 = 0.45×正确率 + 0.35×区分度 + 0.20×(1−min(使用次数/100,1))。</div>
          <p v-if="statError" class="err">{{ statError }}</p>
          <table class="tbl" style="margin-top:10px">
            <thead><tr><th>stableId</th><th class="num">使用</th><th class="num">正确率</th><th class="num">区分度</th><th class="num">质量分</th><th>更新时间</th></tr></thead>
            <tbody>
              <tr v-for="s in itemStats" :key="s.stableId">
                <td class="mono">{{ s.stableId }}</td>
                <td class="num">{{ s.usedCount }}</td>
                <td class="num">{{ (s.correctRate * 100).toFixed(1) }}%</td>
                <td class="num">{{ s.discrimination.toFixed(3) }}</td>
                <td class="num"><b>{{ s.qualityScore.toFixed(3) }}</b></td>
                <td class="tiny muted">{{ s.updatedAt }}</td>
              </tr>
              <tr v-if="!itemStats.length"><td colspan="6" class="empty">暂无回流统计（等待 quickmark 阅卷事件）</td></tr>
            </tbody>
          </table>
        </div>

        <div class="card">
          <div class="card-head"><h3>.ods 多 sheet 导出</h3><span class="tag green">已接入</span></div>
          <div class="notice blue"><b>产品侧直出</b>：<code>item_stat</code> / <code>knowledge_mastery</code> / <code>summary</code> 三个 sheet，mimetype 首位 STORED，不经 LibreOffice。逐题作答明细属 L3 学生数据，不进本服务，故 <b>S-P 表</b>需由阅卷侧生成（<span class="tag amber">[设计]</span>）。</div>
        </div>
      </div>
    </div>
  </section>
</template>
