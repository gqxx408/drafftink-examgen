<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type KnowledgeNode } from '../api'

const props = defineProps<{ schoolId: string }>()
const nodes = ref<KnowledgeNode[]>([])
const selectedPath = ref('')
const subtree = ref<string[]>([])
const ancestors = ref<string[]>([])
const error = ref('')
const info = ref('')

const newNode = ref({
  nodeId: '',
  parentId: '' as string,
  label: '',
  path: '',
  sortOrder: 0,
})

async function load() {
  error.value = ''
  try {
    nodes.value = await api.knowledge.tree(props.schoolId)
  } catch (e) {
    error.value = (e as Error).message
  }
}
onMounted(load)

async function inspect() {
  if (!selectedPath.value) return
  error.value = ''
  try {
    ;[subtree.value, ancestors.value] = await Promise.all([
      api.knowledge.subtree(props.schoolId, selectedPath.value),
      api.knowledge.ancestors(props.schoolId, selectedPath.value),
    ])
  } catch (e) {
    error.value = (e as Error).message
  }
}

async function addNode() {
  error.value = ''
  info.value = ''
  if (!newNode.value.nodeId.trim() || !newNode.value.path.trim() || !newNode.value.label.trim()) {
    error.value = '请填写 nodeId / path / label'
    return
  }
  try {
    await api.knowledge.put({
      schoolId: props.schoolId,
      nodeId: newNode.value.nodeId.trim(),
      parentId: newNode.value.parentId.trim() || null,
      label: newNode.value.label.trim(),
      path: newNode.value.path.trim(),
      sortOrder: newNode.value.sortOrder,
    })
    info.value = '节点已保存（写入前整树校验）'
    newNode.value = { nodeId: '', parentId: '', label: '', path: '', sortOrder: 0 }
    await load()
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <section>
    <div class="bar"><h2>知识点树</h2><button type="button" @click="load">刷新</button></div>
    <p class="hint">path 用 / 分隔，与组卷蓝图 KnowledgeQuota.path 一致；写入前服务端做整树校验（重复 path / 跨校 parent / 环）。</p>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="info" class="ok">{{ info }}</p>

    <div class="bar">
      <label>查看路径 <input v-model="selectedPath" placeholder="数学/一元二次方程" style="min-width: 260px" /></label>
      <button type="button" @click="inspect">子树 / 祖先</button>
    </div>
    <div v-if="subtree.length || ancestors.length" class="cards">
      <div class="card">
        <span class="label">祖先</span>
        <span v-for="p in ancestors" :key="p" class="chip">{{ p }}</span>
      </div>
      <div class="card">
        <span class="label">子树</span>
        <span v-for="p in subtree" :key="p" class="chip">{{ p }}</span>
      </div>
    </div>

    <h3>全部节点（{{ nodes.length }}）</h3>
    <table>
      <thead><tr><th>path</th><th>label</th><th>parentId</th><th>排序</th></tr></thead>
      <tbody>
        <tr v-for="n in nodes" :key="n.nodeId">
          <td><code>{{ n.path }}</code></td>
          <td>{{ n.label }}</td>
          <td>{{ n.parentId ?? '—' }}</td>
          <td>{{ n.sortOrder }}</td>
        </tr>
        <tr v-if="!nodes.length"><td colspan="4" class="empty">暂无知识点节点</td></tr>
      </tbody>
    </table>

    <h3>新增节点</h3>
    <div class="bar">
      <label>nodeId <input v-model="newNode.nodeId" /></label>
      <label>label <input v-model="newNode.label" /></label>
      <label>path <input v-model="newNode.path" placeholder="数学/函数/一次函数" /></label>
      <label>parentId <input v-model="newNode.parentId" /></label>
      <label>排序 <input v-model.number="newNode.sortOrder" type="number" /></label>
      <button type="button" @click="addNode">保存</button>
    </div>
  </section>
</template>
