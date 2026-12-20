<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { clearToken, getServerBase, getToken, setServerUrl, setToken } from './api'
import DashboardView from './views/DashboardView.vue'
import RepoView from './views/RepoView.vue'
import PaperView from './views/PaperView.vue'
import FormulaView from './views/FormulaView.vue'
import KnowledgeView from './views/KnowledgeView.vue'
import EventView from './views/EventView.vue'

type Tab = 'dashboard' | 'repos' | 'papers' | 'formula' | 'knowledge' | 'events'

const token = ref(getToken())
const schoolId = ref(localStorage.getItem('drafftink-sharing-school') ?? 'school-1')
const tab = ref<Tab>('dashboard')
const loginInput = ref('')
const error = ref('')

const loggedIn = computed(() => token.value.length > 0)
const desktop = computed(() => '__TAURI_INTERNALS__' in window)
const serverUrl = ref('')
const serverHint = ref('')

onMounted(async () => {
  if (desktop.value) {
    try {
      serverUrl.value = await getServerBase()
    } catch (e) {
      serverHint.value = (e as Error).message
    }
  }
})

async function saveServer() {
  serverHint.value = ''
  try {
    await setServerUrl(serverUrl.value)
    serverHint.value = '已保存，重启应用后使用新地址'
  } catch (e) {
    serverHint.value = (e as Error).message
  }
}
const tabs: { key: Tab; label: string }[] = [
  { key: 'dashboard', label: '仪表盘' },
  { key: 'repos', label: '题库管理' },
  { key: 'papers', label: '组卷工作台' },
  { key: 'formula', label: '公式校对' },
  { key: 'knowledge', label: '知识点树' },
  { key: 'events', label: '事件与审计' },
]

function login() {
  if (!loginInput.value.trim()) {
    error.value = '请粘贴 drafftink-id 签发的 sharing audience token'
    return
  }
  setToken(loginInput.value.trim())
  token.value = getToken()
  error.value = ''
}

function logout() {
  clearToken()
  token.value = ''
}

function switchTab(next: Tab) {
  tab.value = next
  error.value = ''
}

function saveSchool() {
  localStorage.setItem('drafftink-sharing-school', schoolId.value)
}
</script>

<template>
  <div class="shell">
    <header>
      <h1>drafftink 题库与组卷控制台</h1>
      <div v-if="loggedIn" class="user">
        <label>schoolId <input v-model="schoolId" @change="saveSchool" /></label>
        <button type="button" @click="logout">退出</button>
      </div>
    </header>

    <div v-if="desktop && loggedIn" class="server-config">
      <label>服务器地址 <input v-model="serverUrl" placeholder="http://127.0.0.1:8080" style="min-width: 260px" /></label>
      <button type="button" @click="saveServer">保存</button>
      <span v-if="serverHint" class="hint">{{ serverHint }}</span>
    </div>

    <div v-if="!loggedIn" class="login">
      <h2>登录</h2>
      <p>本控制台不保存密码。请从 drafftink-id 获取 <code>aud=sharing</code> 的短 token 后粘贴至此。</p>
      <textarea v-model="loginInput" rows="4" placeholder="eyJ..."></textarea>
      <button type="button" @click="login">进入</button>
      <p v-if="error" class="error">{{ error }}</p>
    </div>

    <template v-else>
      <nav>
        <button
          v-for="t in tabs"
          :key="t.key"
          type="button"
          :class="{ active: tab === t.key }"
          @click="switchTab(t.key)"
        >{{ t.label }}</button>
      </nav>

      <main>
        <DashboardView v-if="tab === 'dashboard'" :key="`d-${schoolId}`" :school-id="schoolId" />
        <RepoView v-else-if="tab === 'repos'" :key="`r-${schoolId}`" :school-id="schoolId" />
        <PaperView v-else-if="tab === 'papers'" :key="`p-${schoolId}`" :school-id="schoolId" />
        <FormulaView v-else-if="tab === 'formula'" />
        <KnowledgeView v-else-if="tab === 'knowledge'" :key="`k-${schoolId}`" :school-id="schoolId" />
        <EventView v-else-if="tab === 'events'" :key="`e-${schoolId}`" :school-id="schoolId" />
      </main>
    </template>
  </div>
</template>

<style>
:root {
  font-family: system-ui, -apple-system, "Segoe UI", sans-serif;
  color: var(--fg, #1a1a1a);
  background: var(--bg, #fff);
}
body { margin: 0; }
.shell { max-width: 1180px; margin: 0 auto; padding: 20px; }
header { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid #ddd; gap: 16px; }
h1 { font-size: 18px; font-weight: 500; }
h2 { font-size: 15px; font-weight: 500; }
h3 { font-size: 13px; font-weight: 500; margin-top: 20px; }
.user { display: flex; align-items: center; gap: 12px; }
.server-config { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin: 12px 0 0; padding: 10px 12px; border: 1px solid var(--border); border-radius: var(--border-radius-md); }
nav { display: flex; flex-wrap: wrap; gap: 8px; margin: 16px 0; }
nav button { padding: 6px 14px; border: 1px solid #ccc; background: transparent; border-radius: 6px; cursor: pointer; }
nav button.active { border-color: #1565c0; color: #1565c0; }
section { border: 1px solid #ddd; border-radius: 8px; padding: 16px; }
.bar { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin: 12px 0; }
label { font-size: 13px; display: inline-flex; align-items: center; gap: 4px; }
input, textarea { border: 1px solid #ccc; border-radius: 4px; padding: 4px 6px; font: inherit; }
textarea { width: 100%; }
button { cursor: pointer; padding: 4px 10px; border: 1px solid #ccc; border-radius: 4px; background: #fff; }
button:disabled { opacity: 0.5; cursor: not-allowed; }
table { border-collapse: collapse; width: 100%; font-size: 13px; margin-top: 8px; }
th, td { border: 1px solid #ddd; padding: 5px 8px; text-align: left; }
.ops button { padding: 2px 6px; font-size: 12px; margin-right: 4px; }
.cards { display: flex; flex-wrap: wrap; gap: 12px; margin: 12px 0; }
.card { border: 1px solid #ddd; border-radius: 6px; padding: 10px 14px; display: flex; flex-direction: column; gap: 4px; min-width: 120px; }
.label { font-size: 12px; color: #666; }
.chip { display: inline-block; background: #eef3fb; border-radius: 10px; padding: 2px 8px; margin: 2px; font-size: 12px; }
.quotas { font-size: 13px; padding-left: 18px; }
.error { color: #c62828; }
.ok { color: #2e7d32; }
.hint { color: #666; font-size: 12px; }
.empty { color: #888; text-align: center; }
code { font-size: 12px; }
.login { max-width: 520px; }
</style>
