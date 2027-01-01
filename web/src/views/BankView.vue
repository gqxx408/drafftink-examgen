<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import {
  api,
  type CommitRecord,
  type Difficulty,
  type ItemContent,
  type ItemDetail,
  type ItemType,
  type Repo,
  type SearchHit,
} from '../api'
import { IMPORT_TEMPLATE, parseImportText, type ImportRow } from '../importer'

const props = defineProps<{ schoolId: string; query: string }>()
const emit = defineEmits<{ toast: [text: string, sub?: string, tone?: string] }>()

const repos = ref<Repo[]>([])
const selected = ref('')
const items = ref<SearchHit[]>([])
const commits = ref<CommitRecord[]>([])
const keyword = ref('')
const error = ref('')
const busy = ref(false)

const newRepo = ref({ repoId: '', name: '', defaultBranch: 'main' })

// 详情与编辑
const detail = ref<ItemDetail | null>(null)
const editing = ref(false)
const editForm = ref<ItemContent>(emptyContent())
const kpInput = ref('')

// 批量导入
const showImport = ref(false)
const importText = ref('')
const parsedRows = ref<ImportRow[]>([])
const importError = ref('')

const branch = computed(() => repos.value.find(r => r.repoId === selected.value)?.defaultBranch ?? 'main')
const hasSelection = computed(() => !!selected.value)

function emptyContent(): ItemContent {
  return {
    stem: '', options: [], answer: '', analysis: '',
    knowledgePoints: [], difficulty: 'medium', itemType: 'choice', score: 3, source: null,
  }
}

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

watch(() => props.query, () => { keyword.value = props.query; void loadData() })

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

async function openDetail(stableId: string) {
  error.value = ''; editing.value = false
  try {
    detail.value = await api.items.detail(stableId, props.schoolId, selected.value)
    editForm.value = JSON.parse(JSON.stringify(detail.value.content)) as ItemContent
    kpInput.value = editForm.value.knowledgePoints.join(' / ')
  } catch (e) { error.value = (e as Error).message }
}

function startEdit() {
  if (!detail.value) return
  editForm.value = JSON.parse(JSON.stringify(detail.value.content)) as ItemContent
  kpInput.value = editForm.value.knowledgePoints.join(' / ')
  editing.value = true
}

function startCreate() {
  detail.value = null
  editForm.value = emptyContent()
  kpInput.value = ''
  editing.value = true
}

async function saveSingle() {
  if (!hasSelection.value) { error.value = '请先选择题库'; return }
  if (!editForm.value.stem.trim() || !editForm.value.answer.trim()) {
    error.value = '题干与答案必填'; return
  }
  editForm.value.knowledgePoints = kpInput.value.split(/[\/;；]/).map(s => s.trim()).filter(Boolean)
  error.value = ''; busy.value = true
  try {
    const r = await api.items.put(selected.value, {
      schoolId: props.schoolId,
      branch: branch.value,
      stableId: detail.value ? detail.value.stableId : undefined,
      content: editForm.value,
    })
    emit('toast', detail.value ? '题目已更新' : '题目已录入', `${r.stableId} · commit ${r.commitHash.slice(0, 10)}`, 'ok')
    editing.value = false
    await openDetail(r.stableId)
    await loadData()
  } catch (e) { error.value = (e as Error).message }
  finally { busy.value = false }
}

function addOption() {
  const next = String.fromCharCode(65 + editForm.value.options.length)
  if (next > 'D') return
  editForm.value.options.push({ id: next, text: '' })
}
function removeOption(idx: number) { editForm.value.options.splice(idx, 1) }

function parseImport() {
  importError.value = ''
  try {
    parsedRows.value = parseImportText(importText.value)
    if (!parsedRows.value.length) importError.value = '未解析到数据行'
  } catch (e) { parsedRows.value = []; importError.value = (e as Error).message }
}

function onFilePick(e: Event) {
  const file = (e.target as HTMLInputElement).files?.[0]
  if (!file) return
  const reader = new FileReader()
  reader.onload = () => { importText.value = String(reader.result ?? ''); parseImport() }
  reader.readAsText(file, 'utf-8')
}

async function commitImport() {
  if (!hasSelection.value) { importError.value = '请先选择题库'; return }
  const valid = parsedRows.value.filter(r => r.errors.length === 0).map(r => ({ stableId: r.stableId, content: r.content }))
  if (!valid.length) { importError.value = '没有可导入的有效行'; return }
  if (valid.length > 500) { importError.value = '单次最多导入 500 题，请拆分文件'; return }
  importError.value = ''; busy.value = true
  try {
    const r = await api.items.import(selected.value, {
      schoolId: props.schoolId,
      branch: branch.value,
      items: valid,
    })
    emit('toast', '批量导入完成', `${r.imported} 题 · commit ${r.commitHash.slice(0, 10)}`, 'ok')
    showImport.value = false
    importText.value = ''; parsedRows.value = []
    await loadData()
  } catch (e) { importError.value = (e as Error).message }
  finally { busy.value = false }
}

const diffClass: Record<Difficulty, string> = { easy: 'green', medium: '', hard: 'amber' }
const typeLabel: Record<ItemType, string> = { choice: '单选', fill: '填空', essay: '解答', judgment: '判断', short_answer: '简答' }
const badRows = computed(() => parsedRows.value.filter(r => r.errors.length).length)
const goodRows = computed(() => parsedRows.value.length - badRows.value)

onMounted(loadRepos)
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>校本题库</h1><div class="sub">内容寻址版本树 · 题干/选项/答案/解析全量可查看编辑 · CSV/TSV 批量导入</div></div>
      <div class="actions">
        <select v-model="selected" style="width:200px" @change="detail=null;editing=false;loadData()">
          <option v-for="r in repos" :key="r.repoId" :value="r.repoId">{{ r.name }}</option>
        </select>
        <button class="btn" type="button" :disabled="!hasSelection" @click="startCreate">+ 新增题目</button>
        <button class="btn" type="button" :disabled="!hasSelection" @click="showImport = true; importText=''; parsedRows=[]; importError=''">批量导入</button>
        <button class="btn" type="button" @click="loadRepos">刷新</button>
      </div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g4">
      <div class="stat"><div class="k">题库</div><div class="v blue">{{ repos.length }}</div><div class="d">schoolId={{ schoolId }}</div></div>
      <div class="stat"><div class="k">当前库题目</div><div class="v green">{{ items.length }}</div><div class="d">FTS + trgm 检索</div></div>
      <div class="stat"><div class="k">提交</div><div class="v amber">{{ commits.length }}</div><div class="d">Git 式 commit DAG</div></div>
      <div class="stat"><div class="k">工作分支</div><div class="v violet" style="font-size:16px">{{ branch }}</div><div class="d">录题写入此分支</div></div>
    </div>

    <div class="grid g2" style="margin-top:16px; grid-template-columns: minmax(0,1fr) minmax(0,1.05fr)">
      <div class="card">
        <div class="card-head"><h2>题目检索</h2>
          <div class="right"><input v-model="keyword" class="inp" style="width:170px" placeholder="题干关键词" @keyup.enter="loadData" /><button class="btn sm" type="button" @click="loadData">检索</button></div>
        </div>
        <div v-if="!items.length" class="empty">暂无题目，可「新增题目」或「批量导入」</div>
        <div v-for="it in items" :key="it.stableId" class="item-card" style="cursor:pointer" @click="openDetail(it.stableId)">
          <div class="row1">
            <span class="qid">{{ it.stableId.slice(0, 14) }}</span>
            <span v-for="k in it.knowledgePoints" :key="k" class="tag blue">{{ k }}</span>
            <span class="tag">{{ typeLabel[it.itemType] }}</span>
            <span class="tag" :class="diffClass[it.difficulty]">{{ it.difficulty }}</span>
          </div>
          <div class="stem">{{ it.stem }}</div>
          <div class="meta"><span class="tag">blob {{ it.blobHash.slice(0, 10) }}</span><span class="tiny muted">点击查看完整内容</span></div>
        </div>
      </div>

      <div>
        <div class="card" v-if="editing || detail">
          <div class="card-head">
            <h2>{{ editing ? (detail ? '编辑题目' : '新增题目') : '题目详情' }}</h2>
            <span class="hint">{{ detail ? `stableId=${detail.stableId.slice(0, 12)}` : '写入 ' + branch }}</span>
            <div class="right">
              <button v-if="!editing" class="btn sm primary" type="button" @click="startEdit">编辑</button>
              <button v-else class="btn sm" type="button" @click="editing=false; detail ? openDetail(detail.stableId) : null">取消</button>
            </div>
          </div>

          <template v-if="editing">
            <div class="field"><label>题干<textarea v-model="editForm.stem" rows="3" placeholder="支持 $LaTeX$ 公式"></textarea></label></div>
            <div class="field">
              <label>选项 <button class="btn sm ghost" type="button" @click="addOption">+ 添加</button></label>
              <div v-for="(o, i) in editForm.options" :key="o.id" class="bar" style="height:auto">
                <span class="tag blue" style="width:26px;justify-content:center">{{ o.id }}</span>
                <input v-model="o.text" class="inp" style="flex:1" :placeholder="`选项 ${o.id}`" />
                <button class="iconbtn" type="button" @click="removeOption(i)">×</button>
              </div>
            </div>
            <div class="grid g2">
              <div class="field"><label>答案<input v-model="editForm.answer" class="inp" placeholder="必填" /></label></div>
              <div class="field"><label>分值<input v-model.number="editForm.score" class="inp" type="number" min="0" /></label></div>
            </div>
            <div class="field"><label>解析<textarea v-model="editForm.analysis" rows="2"></textarea></label></div>
            <div class="field"><label>知识点（多个用 / 或 ; 分隔）<input v-model="kpInput" class="inp" placeholder="数学/一元二次方程" /></label></div>
            <div class="grid g3">
              <div class="field"><label>难度<select v-model="editForm.difficulty"><option value="easy">基础</option><option value="medium">中档</option><option value="hard">较难</option></select></label></div>
              <div class="field"><label>题型<select v-model="editForm.itemType"><option value="choice">单选</option><option value="fill">填空</option><option value="essay">解答</option><option value="judgment">判断</option><option value="short_answer">简答</option></select></label></div>
              <div class="field"><label>来源<input v-model="editForm.source" class="inp" placeholder="可选" /></label></div>
            </div>
            <button class="btn primary" type="button" :disabled="busy" @click="saveSingle">{{ busy ? '提交中…' : '提交到版本树' }}</button>
          </template>

          <template v-else-if="detail">
            <div class="stem" style="font-size:14px">{{ detail.content.stem }}</div>
            <div v-if="detail.content.options.length" style="padding-left:14px;margin-top:8px;font-size:12.5px;color:var(--fg-2)">
              <div v-for="o in detail.content.options" :key="o.id">{{ o.id }}. {{ o.text }}</div>
            </div>
            <div class="divider"></div>
            <div class="kv">
              <div class="k">答案</div><div class="v">{{ detail.content.answer }}</div>
              <div class="k">解析</div><div class="v">{{ detail.content.analysis || '—' }}</div>
              <div class="k">知识点</div><div class="v">{{ detail.content.knowledgePoints.join(' / ') || '—' }}</div>
              <div class="k">难度 / 题型</div><div class="v">{{ detail.content.difficulty }} / {{ detail.content.itemType }}</div>
              <div class="k">分值</div><div class="v">{{ detail.content.score }}</div>
              <div class="k">stableId</div><div class="v">{{ detail.stableId }}</div>
              <div class="k">blobHash</div><div class="v">{{ detail.blobHash }}</div>
            </div>
          </template>
        </div>
        <div v-else class="card"><div class="empty">点击左侧题目查看详情，或「新增题目」录入</div></div>

        <div class="card">
          <div class="card-head"><h3>版本树</h3><span class="hint">commit → tree → blob，SHA-256 内容寻址</span></div>
          <ul class="commit-list">
            <li v-for="c in commits" :key="c.hash">
              <span class="dot"></span>
              <div><div class="hash">{{ c.hash.slice(0, 12) }}</div><div class="msg">{{ c.message }}</div></div>
              <span class="when">{{ c.author }} · {{ c.createdAt.slice(0, 16) }}</span>
            </li>
            <li v-if="!commits.length" class="muted">暂无提交</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="card" style="margin-top:16px">
      <div class="card-head"><h3>新建题库</h3><span class="hint">repo/item 主键为 TEXT，避免 JS 64 位精度问题</span></div>
      <div class="bar" style="height:auto">
        <input v-model="newRepo.repoId" class="inp" style="width:180px" placeholder="repoId" />
        <input v-model="newRepo.name" class="inp" style="width:200px" placeholder="名称" />
        <input v-model="newRepo.defaultBranch" class="inp" style="width:110px" placeholder="默认分支" />
        <button class="btn sm primary" type="button" @click="createRepo">创建</button>
      </div>
    </div>

    <!-- 批量导入弹窗 -->
    <div v-if="showImport" class="modal-host" @click.self="showImport=false">
      <div class="modal" style="width:min(720px,100%)">
        <div class="mh"><h3>批量导入题目（CSV / TSV）</h3><button class="iconbtn" style="margin-left:auto" type="button" @click="showImport=false">×</button></div>
        <div class="mb">
          <div class="notice blue" style="margin-bottom:12px">
            <b>列格式</b>：题干,答案,选项A..D,解析,知识点,难度,题型,分值,stableId（仅题干与答案必填）。
            写入 {{ branch }}，单次 commit 最多 500 题，全部走内容寻址与 school_id 隔离。
          </div>
          <div class="bar" style="height:auto">
            <button class="btn sm" type="button" @click="importText = IMPORT_TEMPLATE; parseImport()">填入模板</button>
            <input type="file" accept=".csv,.tsv,.txt" @change="onFilePick" />
          </div>
          <textarea v-model="importText" rows="7" class="mono" style="margin-top:10px" placeholder="粘贴 CSV 或 TSV 内容…"></textarea>
          <div class="bar" style="height:auto"><button class="btn sm" type="button" @click="parseImport">解析预览</button></div>
          <p v-if="importError" class="err">{{ importError }}</p>
          <div v-if="parsedRows.length" style="margin-top:10px">
            <span class="tag green">有效 {{ goodRows }}</span> <span v-if="badRows" class="tag red" style="margin-left:6px">错误 {{ badRows }}</span>
            <table class="tbl" style="margin-top:8px">
              <thead><tr><th>#</th><th>题干</th><th>答案</th><th>知识点</th><th>校验</th></tr></thead>
              <tbody>
                <tr v-for="(r, i) in parsedRows.slice(0, 20)" :key="i">
                  <td class="num">{{ i + 1 }}</td><td>{{ r.content.stem.slice(0, 46) }}</td><td>{{ r.content.answer }}</td>
                  <td class="tiny">{{ r.content.knowledgePoints.join(' / ') }}</td>
                  <td><span class="tag" :class="r.errors.length ? 'red' : 'green'">{{ r.errors.length ? r.errors[0] : '通过' }}</span></td>
                </tr>
              </tbody>
            </table>
            <p v-if="parsedRows.length > 20" class="tiny muted">仅预览前 20 行，共 {{ parsedRows.length }} 行</p>
          </div>
        </div>
        <div class="mf">
          <button class="btn" type="button" @click="showImport=false">取消</button>
          <button class="btn primary" type="button" :disabled="busy || goodRows === 0" @click="commitImport">{{ busy ? '导入中…' : `导入 ${goodRows} 题` }}</button>
        </div>
      </div>
    </div>
  </section>
</template>
