<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { clearToken, getServerBase, getToken, setServerUrl, setToken } from './api'
import WorkbenchView from './views/WorkbenchView.vue'
import BankView from './views/BankView.vue'
import PapersView from './views/PapersView.vue'
import FormulaView from './views/FormulaView.vue'
import StatsView from './views/StatsView.vue'
import ReviewView from './views/ReviewView.vue'

type Page = 'workbench' | 'bank' | 'papers' | 'formula' | 'stats' | 'review'

const groups: { title: string; items: { key: Page; icon: string; label: string }[] }[] = [
  { title: '组卷与题库', items: [
    { key: 'workbench', icon: '◧', label: '组卷工作台' },
    { key: 'bank', icon: '▤', label: '校本题库' },
    { key: 'papers', icon: '▣', label: '试卷与版本' },
    { key: 'formula', icon: '∑', label: '公式资产' },
  ] },
  { title: '质量与合规', items: [
    { key: 'stats', icon: '◫', label: '质量分析' },
    { key: 'review', icon: '⛨', label: '审核与事件' },
  ] },
]

const token = ref(getToken())
const schoolId = ref(localStorage.getItem('drafftink-sharing-school') ?? 'school-1')
const page = ref<Page>('workbench')
const loginInput = ref('')
const loginError = ref('')
const query = ref('')
const desktop = computed(() => '__TAURI_INTERNALS__' in window)
const serverUrl = ref('')
const serverHint = ref('')
const loggedIn = computed(() => token.value.length > 0)

const toasts = ref<{ id: number; text: string; sub?: string; tone?: string }[]>([])
let toastSeq = 0
function toast(text: string, sub?: string, tone?: string) {
  const id = ++toastSeq
  toasts.value.push({ id, text, sub, tone })
  window.setTimeout(() => { toasts.value = toasts.value.filter(t => t.id !== id) }, 3600)
}

onMounted(async () => {
  if (desktop.value) {
    try { serverUrl.value = await getServerBase() } catch (e) { serverHint.value = (e as Error).message }
  }
})

function login() {
  if (!loginInput.value.trim()) { loginError.value = '请粘贴 drafftink-id 签发的 aud=sharing 短 token'; return }
  setToken(loginInput.value.trim())
  token.value = getToken()
  loginError.value = ''
}
function logout() { clearToken(); token.value = '' }
function saveSchool() { localStorage.setItem('drafftink-sharing-school', schoolId.value) }
async function saveServer() {
  serverHint.value = ''
  try { await setServerUrl(serverUrl.value); serverHint.value = '已保存，重启应用后生效' }
  catch (e) { serverHint.value = (e as Error).message }
}
function goto(key: Page) { page.value = key; query.value = '' }
</script>

<template>
  <div v-if="!loggedIn" class="login-wrap">
    <div class="login-card">
      <h2>登录题库与组卷控制台</h2>
      <p>本控制台不保存密码。请从 drafftink-id 获取 <code>aud=sharing</code> 的短 token 并粘贴至此。</p>
      <textarea v-model="loginInput" rows="4" placeholder="eyJ..." style="margin:12px 0"></textarea>
      <p v-if="loginError" class="err">{{ loginError }}</p>
      <button class="btn primary" type="button" @click="login">进入</button>
    </div>
  </div>

  <div v-else class="workbench">
    <header class="topbar">
      <div class="brand"><span class="logo">∑</span>drafftink <small>/ examgen · 校本题库与组卷</small></div>
      <input v-model="query" class="topsearch" placeholder="搜索题目 ID / 知识点 / paper_id …" />
      <div class="spacer"></div>
      <span class="topchip">aud=sharing</span>
      <span class="topchip">gateway :8080</span>
      <span class="topchip">RS256 · JWKS</span>
      <div class="avatar">T</div>
    </header>

    <div class="shell">
      <aside class="sidebar">
        <div v-for="g in groups" :key="g.title" class="nav-group">
          <div class="nav-title">{{ g.title }}</div>
          <div v-for="item in g.items" :key="item.key"
               class="nav-item" :class="{ active: page === item.key }" @click="goto(item.key)">
            <span class="ic">{{ item.icon }}</span><span>{{ item.label }}</span>
          </div>
        </div>
        <div class="side-note">
          <b>契约红线</b><br>事件正文只放 ID / 哈希 / 版本 / 时间，不含成绩、姓名、凭据。<br><br>
          数据域 schoolId=<b>{{ schoolId }}</b>
        </div>
        <div v-if="desktop" class="server-config">
          <label class="tiny muted">服务器地址</label>
          <input v-model="serverUrl" class="inp" placeholder="http://127.0.0.1:8080" />
          <button class="btn sm" type="button" @click="saveServer">保存</button>
          <span v-if="serverHint" class="tiny muted">{{ serverHint }}</span>
        </div>
        <div class="side-note" style="margin-top:12px">
          <label class="tiny muted">schoolId</label>
          <input v-model="schoolId" class="inp" style="margin-top:4px" @change="saveSchool" />
          <button class="btn sm ghost" style="margin-top:8px" type="button" @click="logout">退出登录</button>
        </div>
      </aside>

      <main class="main">
        <WorkbenchView v-if="page === 'workbench'" :school-id="schoolId" :query="query" @toast="(a, b, c) => toast(a, b, c)" />
        <BankView v-else-if="page === 'bank'" :school-id="schoolId" :query="query" @toast="(a, b, c) => toast(a, b, c)" />
        <PapersView v-else-if="page === 'papers'" :school-id="schoolId" @toast="(a, b, c) => toast(a, b, c)" />
        <FormulaView v-else-if="page === 'formula'" :school-id="schoolId" @toast="(a, b, c) => toast(a, b, c)" />
        <StatsView v-else-if="page === 'stats'" :school-id="schoolId" />
        <ReviewView v-else-if="page === 'review'" :school-id="schoolId" @toast="(a, b, c) => toast(a, b, c)" />
      </main>
    </div>

    <div class="toast-host">
      <div v-for="t in toasts" :key="t.id" class="toast" :class="t.tone">
        <div>{{ t.text }}</div><div v-if="t.sub" class="t2">{{ t.sub }}</div>
      </div>
    </div>
  </div>
</template>
