<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api, type KnowledgeNode, type Repo, type SearchHit } from '../api'

const props = defineProps<{ schoolId: string }>()

const repos = ref<Repo[]>([])
const selected = ref('')
const nodes = ref<KnowledgeNode[]>([])
const hits = ref<SearchHit[]>([])
const selectedPath = ref('')
const subtree = ref<string[]>([])
const ancestors = ref<string[]>([])
const error = ref('')

onMounted(async () => {
  error.value = ''
  try {
    const [r, n] = await Promise.all([api.repos.list(props.schoolId), api.knowledge.tree(props.schoolId)])
    repos.value = r
    nodes.value = n
    if (r.length) { selected.value = r[0]!.repoId; await loadItems() }
  } catch (e) { error.value = (e as Error).message }
})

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

// 真实统计：按知识点路径统计检索结果里的题目数（覆盖度），非模拟 CTT。
const coverage = computed(() => {
  const counts = new Map<string, number>()
  for (const h of hits.value) for (const k of h.knowledgePoints) counts.set(k, (counts.get(k) ?? 0) + 1)
  return nodes.value.map(n => ({ node: n, count: counts.get(n.path) ?? 0 }))
})
const maxCount = computed(() => Math.max(1, ...coverage.value.map(c => c.count)))
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>质量分析</h1><div class="sub">知识点覆盖度来自真实题库 · 版本与公式基线可核 · S-P / CTT 明细为 [设计] 未接入</div></div>
      <div class="actions">
        <select v-model="selected" style="width:200px" @change="loadItems"><option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}</option></select>
      </div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g4">
      <div class="stat"><div class="k">知识点节点</div><div class="v blue">{{ nodes.length }}</div><div class="d">多级树 · path 分隔</div></div>
      <div class="stat"><div class="k">检索题目</div><div class="v green">{{ hits.length }}</div><div class="d">L2 公开字段</div></div>
      <div class="stat"><div class="k">公式基线</div><div class="v amber">3119</div><div class="d">EM 47.26% / ED&lt;0.1 75.28%</div></div>
      <div class="stat"><div class="k">审计</div><div class="v violet">append-only</div><div class="d">payload 只记哈希</div></div>
    </div>

    <div class="grid g2" style="margin-top:16px">
      <div class="card">
        <div class="card-head"><h2>知识点达成率</h2><span class="hint">题目数按知识点 path 统计（真实数据）</span></div>
        <div v-for="c in coverage" :key="c.node.nodeId" style="margin-bottom:11px">
          <div style="display:flex;justify-content:space-between;font-size:12px;margin-bottom:4px">
            <span>{{ c.node.label }} <span class="tiny muted">{{ c.node.path }}</span></span>
            <span class="mono">{{ c.count }} 题</span>
          </div>
          <div class="bar"><i :class="c.count > maxCount * 0.6 ? 'green' : c.count > 0 ? '' : 'amber'" :style="{ width: `${Math.round(c.count / maxCount * 100)}%` }"></i></div>
        </div>
        <div v-if="!coverage.length" class="empty">暂无知识点节点</div>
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
          <div class="card-head"><h3>S-P 表 / CTT p·D 明细 / .ods 多 sheet 导出</h3><span class="tag amber">[设计] 未接入</span></div>
          <div class="notice">后端目前没有统计端点：题目检索只返回 L2 字段（不含作答明细），因此 p 值、区分度 D 与 S-P 矩阵无法在控制台计算。数据落地后按 <code>item_stat</code> 接入，导出走产品侧直出 <code>.ods</code>，不经 LibreOffice。</div>
        </div>
      </div>
    </div>
  </section>
</template>
