<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type CommitRecord, type Repo, type SearchHit } from '../api'

const props = defineProps<{ schoolId: string }>()
const repos = ref<Repo[]>([])
const selected = ref('')
const items = ref<SearchHit[]>([])
const commits = ref<CommitRecord[]>([])
const keyword = ref('')
const error = ref('')
const info = ref('')

const newRepo = ref({ repoId: '', name: '', defaultBranch: 'main' })

async function loadRepos() {
  error.value = ''
  try {
    repos.value = await api.repos.list(props.schoolId)
    if (!selected.value && repos.value.length) selected.value = repos.value[0]!.repoId
    await loadRepoData()
  } catch (e) {
    error.value = (e as Error).message
  }
}

async function loadRepoData() {
  if (!selected.value) return
  error.value = ''
  try {
    const [page, history] = await Promise.all([
      api.items.list(selected.value, props.schoolId, { keyword: keyword.value, limit: 50 }),
      api.commits.list(selected.value, props.schoolId, 20),
    ])
    items.value = page.items
    commits.value = history
  } catch (e) {
    error.value = (e as Error).message
  }
}

async function createRepo() {
  error.value = ''
  info.value = ''
  if (!newRepo.value.repoId.trim() || !newRepo.value.name.trim()) {
    error.value = '请填写 repoId 与名称'
    return
  }
  try {
    await api.repos.create({
      schoolId: props.schoolId,
      repoId: newRepo.value.repoId.trim(),
      name: newRepo.value.name.trim(),
      defaultBranch: newRepo.value.defaultBranch || 'main',
    })
    newRepo.value = { repoId: '', name: '', defaultBranch: 'main' }
    info.value = '题库已创建'
    await loadRepos()
  } catch (e) {
    error.value = (e as Error).message
  }
}

onMounted(loadRepos)
defineExpose({ load: loadRepos })
</script>

<template>
  <section>
    <div class="bar">
      <h2>题库管理</h2>
      <button type="button" @click="loadRepos">刷新</button>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="info" class="ok">{{ info }}</p>

    <div class="bar">
      <label>题库
        <select v-model="selected" @change="loadRepoData">
          <option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}（{{ r.repoId }}）</option>
        </select>
      </label>
      <label>关键词 <input v-model="keyword" placeholder="题干关键词" @keyup.enter="loadRepoData" /></label>
      <button type="button" @click="loadRepoData">检索</button>
    </div>

    <p v-if="repos.length === 0" class="hint">暂无题库，先在下方创建一个。</p>

    <h3>题目（只返回 L2 字段，答案/解析不进检索）</h3>
    <table>
      <thead><tr><th>stableId</th><th>题干</th><th>难度</th><th>题型</th><th>知识点</th></tr></thead>
      <tbody>
        <tr v-for="it in items" :key="it.stableId">
          <td><code>{{ it.stableId }}</code></td>
          <td>{{ it.stem }}</td>
          <td>{{ it.difficulty }}</td>
          <td>{{ it.itemType }}</td>
          <td>{{ it.knowledgePoints.join(' / ') }}</td>
        </tr>
        <tr v-if="!items.length"><td colspan="5" class="empty">暂无题目</td></tr>
      </tbody>
    </table>

    <h3>提交历史</h3>
    <table>
      <thead><tr><th>commit</th><th>说明</th><th>作者</th><th>时间</th></tr></thead>
      <tbody>
        <tr v-for="c in commits" :key="c.hash">
          <td><code>{{ c.hash.slice(0, 12) }}</code></td>
          <td>{{ c.message }}</td>
          <td>{{ c.author }}</td>
          <td>{{ c.createdAt }}</td>
        </tr>
        <tr v-if="!commits.length"><td colspan="4" class="empty">暂无提交</td></tr>
      </tbody>
    </table>

    <h3>新建题库</h3>
    <div class="bar">
      <label>repoId <input v-model="newRepo.repoId" placeholder="math-bank" /></label>
      <label>名称 <input v-model="newRepo.name" placeholder="初中数学题库" /></label>
      <label>默认分支 <input v-model="newRepo.defaultBranch" /></label>
      <button type="button" @click="createRepo">创建</button>
    </div>
  </section>
</template>
