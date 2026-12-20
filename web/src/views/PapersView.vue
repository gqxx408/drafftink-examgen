<script setup lang="ts">
import { ref } from 'vue'
import { api, getToken, type PaperRecord } from '../api'

defineProps<{ schoolId: string }>()
const emit = defineEmits<{ toast: [text: string, sub?: string, tone?: string] }>()

const paperId = ref('')
const commit = ref('')
const sid = ref('')
const record = ref<PaperRecord | null>(null)
const error = ref('')
const capability = ref('')

async function fetchByRef() {
  error.value = ''
  if (!paperId.value || !commit.value || !sid.value) { error.value = '请填写 paperId / commit / sid（试卷卡三元组）'; return }
  try {
    record.value = await api.papers.byRef(paperId.value, commit.value, sid.value)
    emit('toast', '试卷已按引用拉取', record.value.paperId, 'ok')
  } catch (e) { error.value = (e as Error).message }
}

async function issueCapability() {
  error.value = ''
  if (!record.value) return
  try {
    const r = await api.papers.capability({ schoolId: (record.value as PaperRecord).schoolId, paperId: record.value.paperId })
    capability.value = r.capabilityToken
    emit('toast', '卡券已签发', `jti=${r.jti.slice(0, 12)} · aud=${r.audience}`, 'ok')
  } catch (e) { error.value = (e as Error).message }
}

async function exportOdt() {
  if (!record.value) return
  try {
    const url = await api.papers.exportUrl(record.value.paperId, record.value.schoolId)
    const response = await fetch(url, { headers: { Authorization: `Bearer ${getToken()}` } })
    if (!response.ok) throw new Error(`导出失败（${response.status}）`)
    const a = document.createElement('a')
    a.href = URL.createObjectURL(await response.blob())
    a.download = `${record.value.paperId}.odt`
    a.click()
    URL.revokeObjectURL(a.href)
  } catch (e) { error.value = (e as Error).message }
}
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>试卷与版本</h1><div class="sub">paper_id + commit 内容寻址 · 按引用可重放导出 · 试卷卡只传 ID 与哈希</div></div>
      <div class="actions"><button class="btn primary" type="button" :disabled="!record" @click="exportOdt">导出 ODT</button></div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g2">
      <div>
        <div class="card">
          <div class="card-head"><h2>按引用拉取</h2><span class="hint">试卷卡三元组，不传题目正文</span></div>
          <div class="field"><label>paperId<input v-model="paperId" class="inp" placeholder="P-2026-FINAL" /></label></div>
          <div class="grid g2">
            <div class="field"><label>commit<input v-model="commit" class="inp" placeholder="f3c81a2" /></label></div>
            <div class="field"><label>sid<input v-model="sid" class="inp" placeholder="a1b2c3…" /></label></div>
          </div>
          <button class="btn primary" type="button" @click="fetchByRef">拉取试卷</button>
          <div v-if="record" class="kv" style="margin-top:16px">
            <div class="k">paper_id</div><div class="v">{{ record.paperId }}</div>
            <div class="k">commit</div><div class="v">{{ record.commitHash }}</div>
            <div class="k">sid</div><div class="v">{{ record.sid }}</div>
            <div class="k">doc_hash</div><div class="v">{{ record.docHash }}</div>
            <div class="k">seed</div><div class="v">{{ record.seed }}</div>
            <div class="k">created_by</div><div class="v">{{ record.createdBy }}</div>
            <div class="k">created_at</div><div class="v">{{ record.createdAt }}</div>
          </div>
        </div>

        <div class="card" v-if="record">
          <div class="card-head"><h3>跨产品协作</h3><span class="hint">卡券受众/资源/撤销由 drafftink-id 管辖</span></div>
          <button class="btn" type="button" @click="issueCapability">签发 viewer 卡券</button>
          <textarea v-if="capability" class="mono" readonly :value="capability" style="margin-top:10px;max-height:90px"></textarea>
          <div class="notice" style="margin-top:10px"><b>深链只传 ticket / 三元组</b>，不传字节与路径；签名有效不等于未撤销，消费端必须再查撤销状态。</div>
        </div>
      </div>

      <div>
        <div class="card">
          <div class="card-head"><h2>试卷预览</h2><span class="hint">浏览器原生 MathML；与导出 ODT 同一份 plan</span></div>
          <div v-if="!record" class="empty">按引用拉取试卷后在此预览</div>
          <div v-else class="paper-wrap">
            <article class="paper">
              <h2>校本题库试卷</h2>
              <div class="paper-sub">paper_id={{ record.paperId }} · commit={{ record.commitHash.slice(0, 12) }} · sid={{ record.sid }}</div>
              <div class="paper-line"></div>
              <div v-for="(q, i) in record.questions" :key="q.stableId" class="q">
                <span class="qn">{{ i + 1 }}.</span> {{ q.stem }}
                <span class="qs">{{ q.score }} 分 · {{ q.minutes }} 分钟</span>
                <div v-if="q.options.length" class="opt"><span v-for="o in q.options" :key="o[0]">{{ o[0] }}. {{ o[1] }}</span></div>
              </div>
              <div class="footer-note">内容寻址定稿 · 公式以 MathML 写入 ODT · verify_odf.py --require-math 验收</div>
            </article>
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
