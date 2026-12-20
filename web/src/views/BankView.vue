<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type CommitRecord, type Difficulty, type ItemType, type Repo, type SearchHit } from '../api'

const props = defineProps<{ schoolId: string; query: string }>()
const emit = defineEmits<{ toast: [text: string, sub?: string, tone?: string] }>()

const repos = ref<Repo[]>([])
const selected = ref('')
const items = ref<SearchHit[]>([])
const commits = ref<CommitRecord[]>([])
const keyword = ref('')
const error = ref('')
const newRepo = ref({ repoId: '', name: '', defaultBranch: 'main' })

async function loadRepos() {
  error.value = ''
  try {
    repos.value = await api.repos.list(props.schoolId)
    if (!selected.value && repos.value.length) selected.value = repos.value[0]!.repoId
    await loadData()
  } catch (e) { error.value = (e as Error).message }
}

async function loadData() {
  if (!selected.value) return
  error.value = ''
  try {
    const q = keyword.value || props.query
    const [page, history] = await Promise.all([
      api.items.list(selected.value, props.schoolId, { keyword: q, limit: 50 }),
      api.commits.list(selected.value, props.schoolId, 20),
    ])
    items.value = page.items
    commits.value = history
  } catch (e) { error.value = (e as Error).message }
}

async function createRepo() {
  error.value = ''
  if (!newRepo.value.repoId.trim() || !newRepo.value.name.trim()) { error.value = '请填写 repoId 与名称'; return }
  try {
    await api.repos.create({
      schoolId: props.schoolId,
      repoId: newRepo.value.repoId.trim(),
      name: newRepo.value.name.trim(),
      defaultBranch: newRepo.value.defaultBranch || 'main',
    })
    emit('toast', '题库已创建', newRepo.value.repoId, 'ok')
    newRepo.value = { repoId: '', name: '', defaultBranch: 'main' }
    await loadRepos()
  } catch (e) { error.value = (e as Error).message }
}

const diffClass: Record<Difficulty, string> = { easy: 'green', medium: '', hard: 'amber' }
const typeLabel: Record<ItemType, string> = { choice: '单选', fill: '填空', essay: '解答', judgment: '判断', short_answer: '简答' }

onMounted(loadRepos)
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>校本题库</h1><div class="sub">内容寻址版本树 · 字段级三方合并 · L3 敏感分级 · 检索只返回 L2 字段</div></div>
      <div class="actions">
        <select v-model="selected" style="width:200px" @change="loadData"><option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}</option></select>
        <button class="btn" type="button" @click="loadRepos">刷新</button>
      </div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g4">
      <div class="stat"><div class="k">题库</div><div class="v blue">{{ repos.length }}</div><div class="d">schoolId={{ schoolId }}</div></div>
      <div class="stat"><div class="k">当前库题目</div><div class="v green">{{ items.length }}</div><div class="d">FTS + trgm 检索</div></div>
      <div class="stat"><div class="k">提交</div><div class="v amber">{{ commits.length }}</div><div class="d">Git 式 commit DAG</div></div>
      <div class="stat"><div class="k">默认分支</div><div class="v violet" style="font-size:16px">{{ repos.find(r => r.repoId === selected)?.defaultBranch ?? '—' }}</div><div class="d">branch / tag / revert / MR</div></div>
    </div>

    <div class="grid g2" style="margin-top:16px">
      <div class="card">
        <div class="card-head"><h2>题目检索</h2>
          <div class="right"><input v-model="keyword" class="inp" style="width:190px" placeholder="题干关键词" @keyup.enter="loadData" /><button class="btn sm" type="button" @click="loadData">检索</button></div>
        </div>
        <div v-if="!items.length" class="empty">暂无题目</div>
        <div v-for="it in items" :key="it.stableId" class="item-card">
          <div class="row1">
            <span class="qid">{{ it.stableId.slice(0, 14) }}</span>
            <span v-for="k in it.knowledgePoints" :key="k" class="tag blue">{{ k }}</span>
            <span class="tag">{{ typeLabel[it.itemType] }}</span>
            <span class="tag" :class="diffClass[it.difficulty]">{{ it.difficulty }}</span>
          </div>
          <div class="stem">{{ it.stem }}</div>
          <div class="meta"><span class="tag">blob {{ it.blobHash.slice(0, 10) }}</span><span class="tiny muted">答案/解析不进检索索引</span></div>
        </div>
      </div>

      <div>
        <div class="card">
          <div class="card-head"><h2>版本树</h2><span class="hint">commit → tree → blob，SHA-256 内容寻址</span></div>
          <ul class="commit-list">
            <li v-for="c in commits" :key="c.hash">
              <span class="dot"></span>
              <div><div class="hash">{{ c.hash.slice(0, 12) }}</div><div class="msg">{{ c.message }}</div></div>
              <span class="when">{{ c.author }} · {{ c.createdAt.slice(0, 16) }}</span>
            </li>
            <li v-if="!commits.length" class="muted">暂无提交</li>
          </ul>
        </div>

        <div class="card">
          <div class="card-head"><h3>新建题库</h3><span class="hint">repo/item 主键为 TEXT，避免 JS 64 位精度问题</span></div>
          <div class="field"><label>repoId<input v-model="newRepo.repoId" class="inp" placeholder="math-bank" /></label></div>
          <div class="field"><label>名称<input v-model="newRepo.name" class="inp" placeholder="初中数学题库" /></label></div>
          <div class="field"><label>默认分支<input v-model="newRepo.defaultBranch" class="inp" /></label></div>
          <button class="btn primary" type="button" @click="createRepo">创建</button>
        </div>
      </div>
    </div>
  </section>
</template>
