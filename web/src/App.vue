<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import {
  api,
  clearToken,
  getActor,
  getServerBase,
  getToken,
  getTokenExpiry,
  setActor,
  setServerUrl,
  setToken,
  setTokenExpiry,
  UNAUTHORIZED_EVENT,
  type Actor,
} from './api'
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

const TOKEN_EXPIRED = '会话已过期，请重新登录'

const PAGES: Page[] = ['workbench', 'bank', 'papers', 'formula', 'stats', 'review']

function pageFromHash(): Page {
  const key = window.location.hash.replace(/^#\/?/, '') as Page
  return PAGES.includes(key) ? key : 'workbench'
}

const token = ref(getToken())
const actor = ref<Actor | null>(getActor())
const schoolId = ref(localStorage.getItem('drafftink-sharing-school') ?? 'school-1')
const page = ref<Page>(pageFromHash())
const query = ref('')
const desktop = computed(() => '__TAURI_INTERNALS__' in window)
const serverUrl = ref('')
const serverHint = ref('')
const loggedIn = computed(() => token.value.length > 0)

// 登录表单
const username = ref('')
const password = ref('')
const loginError = ref('')
const loggingIn = ref(false)
const usePasteToken = ref(false)
const tokenInput = ref('')

// 会话过期倒计时
const now = ref(Date.now())
const expiresAt = ref<number | null>(getTokenExpiry())
let ticker: number | undefined
const remainingText = computed(() => {
  if (!expiresAt.value) return ''
  const left = Math.max(0, Math.floor((expiresAt.value - now.value) / 1000))
  const m = Math.floor(left / 60)
  const s = left % 60
  return `${m}:${String(s).padStart(2, '0')}`
})

const toasts = ref<{ id: number; text: string; sub?: string; tone?: string }[]>([])
let toastSeq = 0
function toast(text: string, sub?: string, tone?: string) {
  const id = ++toastSeq
  toasts.value.push({ id, text, sub, tone })
  window.setTimeout(() => { toasts.value = toasts.value.filter(t => t.id !== id) }, 3600)
}

function logout() {
  clearToken()
  token.value = ''
  actor.value = null
  expiresAt.value = null
  page.value = 'workbench'
}

function onUnauthorized() {
  logout()
  loginError.value = TOKEN_EXPIRED
}

onMounted(async () => {
  if (desktop.value) {
    try { serverUrl.value = await getServerBase() } catch (e) { serverHint.value = (e as Error).message }
  }
  window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized)
  window.addEventListener('hashchange', () => { page.value = pageFromHash() })
  if (!window.location.hash) window.history.replaceState(null, '', `#/${page.value}`)
  ticker = window.setInterval(() => {
    now.value = Date.now()
    if (loggedIn.value && expiresAt.value && now.value >= expiresAt.value) onUnauthorized()
  }, 1000)
  // 已有 token：刷新 actor（可能来自旧版粘贴 token）
  if (loggedIn.value && !actor.value) {
    try { actor.value = await api.auth.userinfo(); setActor(actor.value) } catch { /* 401 已由拦截器处理 */ }
  }
})
onUnmounted(() => {
  window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized)
  if (ticker) window.clearInterval(ticker)
})

async function login() {
  loginError.value = ''
  if (!username.value.trim()) { loginError.value = '请输入用户名'; return }
  if (!password.value) { loginError.value = '请输入密码'; return }
  loggingIn.value = true
  try {
    const r = await api.auth.login(username.value.trim(), password.value)
    setToken(r.accessToken)
    setTokenExpiry(r.expiresIn)
    token.value = r.accessToken
    expiresAt.value = getTokenExpiry()
    now.value = Date.now()
    password.value = ''
    try {
      actor.value = await api.auth.userinfo()
      setActor(actor.value)
      if (actor.value.scope.schoolId) {
        schoolId.value = actor.value.scope.schoolId
        localStorage.setItem('drafftink-sharing-school', schoolId.value)
      }
    } catch { /* userinfo 失败不阻断登录 */ }
    toast('登录成功', actor.value ? `${actor.value.id} · ${actor.value.role}` : '', 'ok')
  } catch (e) {
    loginError.value = (e as Error).message || '用户名或密码错误'
  } finally {
    loggingIn.value = false
  }
}

async function loginWithToken() {
  loginError.value = ''
  const t = tokenInput.value.trim()
  if (!t) { loginError.value = '请粘贴 token'; return }
  setToken(t)
  setTokenExpiry(undefined)
  token.value = t
  expiresAt.value = null
  tokenInput.value = ''
  try {
    actor.value = await api.auth.userinfo()
    setActor(actor.value)
    if (actor.value.scope.schoolId) schoolId.value = actor.value.scope.schoolId
  } catch { actor.value = null }
}

function saveSchool() { localStorage.setItem('drafftink-sharing-school', schoolId.value) }
async function saveServer() {
  serverHint.value = ''
  try { await setServerUrl(serverUrl.value); serverHint.value = '已保存，重启应用后生效' }
  catch (e) { serverHint.value = (e as Error).message }
}
function goto(key: Page) {
  page.value = key
  query.value = ''
  window.location.hash = `#/${key}`
}

const roleLabel: Record<string, string> = {
  teacher: '教师', class_teacher: '班主任', dean: '教务', school_admin: '校管',
  asset_admin: '资产管理员', student: '学生', parent: '家长',
}
</script>

<template>
  <div v-if="!loggedIn" class="login-wrap">
    <div class="login-card">
      <h2>登录题库与组卷控制台</h2>
      <p>使用 drafftink-id 账号登录，自动签发 <code>aud=sharing</code> 短 token（不保存密码）。</p>

      <template v-if="!usePasteToken">
        <div class="field"><label>用户名<input v-model="username" class="inp" autocomplete="username" @keyup.enter="login" /></label></div>
        <div class="field"><label>密码<input v-model="password" class="inp" type="password" autocomplete="current-password" @keyup.enter="login" /></label></div>
        <p v-if="loginError" class="err">{{ loginError }}</p>
        <button class="btn primary" type="button" :disabled="loggingIn" @click="login">{{ loggingIn ? '登录中…' : '登录' }}</button>
        <p class="tiny muted" style="margin-top:10px">
          没有账号？由 drafftink-id 创建（一键环境预置 teacher / teacher123）。
          <a href="#" @click.prevent="usePasteToken = true; loginError = ''">改用粘贴 token</a>
        </p>
      </template>

      <template v-else>
        <p class="tiny muted">调试/卡券场景：粘贴 drafftink-id 签发的短 token。</p>
        <textarea v-model="tokenInput" rows="4" placeholder="eyJ..." style="margin:10px 0"></textarea>
        <p v-if="loginError" class="err">{{ loginError }}</p>
        <button class="btn primary" type="button" @click="loginWithToken">使用该 token</button>
        <p class="tiny muted" style="margin-top:10px"><a href="#" @click.prevent="usePasteToken = false; loginError = ''">返回账号密码登录</a></p>
      </template>
    </div>
  </div>

  <div v-else class="workbench">
    <header class="topbar">
      <div class="brand"><span class="logo">∑</span>drafftink <small>/ examgen · 校本题库与组卷</small></div>
      <input v-model="query" class="topsearch" placeholder="搜索题目 ID / 知识点 / paper_id …" />
      <div class="spacer"></div>
      <span class="topchip">aud=sharing</span>
      <span class="topchip" v-if="remainingText">会话 {{ remainingText }}</span>
      <span class="topchip">{{ actor ? (roleLabel[actor.role] ?? actor.role) : '已登录' }}</span>
      <div class="avatar" :title="actor?.id">{{ (actor?.id ?? 'T').slice(0, 1).toUpperCase() }}</div>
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
          <template v-if="actor">
            登录：<b>{{ actor.id }}</b>（{{ roleLabel[actor.role] ?? actor.role }}）<br>
          </template>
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
