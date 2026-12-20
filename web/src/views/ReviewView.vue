<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type AuditRecord, type OutboxEvent } from '../api'

const props = defineProps<{ schoolId: string }>()
const emit = defineEmits<{ toast: [text: string, sub?: string, tone?: string] }>()

const outbox = ref<OutboxEvent[]>([])
const audit = ref<AuditRecord[]>([])
const error = ref('')
const operationId = ref('')
const reviewStatus = ref<{ operationId: string; status: string } | null>(null)
const reason = ref('')

async function load() {
  error.value = ''
  try {
    ;[outbox.value, audit.value] = await Promise.all([
      api.events.outbox(props.schoolId, 0, 50),
      api.audit(props.schoolId, 50),
    ])
  } catch (e) { error.value = (e as Error).message }
}
onMounted(load)

async function ack(eventId: string) {
  error.value = ''
  try {
    const r = await api.events.ack(props.schoolId, eventId)
    emit('toast', r.firstAck ? '事件已确认' : '事件此前已确认', eventId.slice(0, 16), 'ok')
    await load()
  } catch (e) { error.value = (e as Error).message }
}

async function status() {
  error.value = ''
  try { reviewStatus.value = await api.reviews.status(operationId.value.trim(), props.schoolId) }
  catch (e) { error.value = (e as Error).message }
}

async function decide(approved: boolean) {
  error.value = ''
  if (!operationId.value.trim()) { error.value = '请填写 operationId'; return }
  try {
    const r = await api.reviews.decide(operationId.value.trim(), props.schoolId, approved, reason.value)
    reviewStatus.value = r
    emit('toast', approved ? '已同意' : '已反对', r.status, approved ? 'ok' : 'warn')
    reason.value = ''
  } catch (e) { error.value = (e as Error).message }
}

function topicOf(e: OutboxEvent) { return e.envelope?.topic ?? '' }
function eventIdOf(e: OutboxEvent) { return e.envelope?.eventId ?? '' }
</script>

<template>
  <section>
    <div class="page-head">
      <div><h1>审核与事件</h1><div class="sub">outbox 幂等/因果暂存 · 事件正文只放 ID 与哈希 · 双人复核 · 审计 append-only</div></div>
      <div class="actions"><button class="btn" type="button" @click="load">刷新</button></div>
    </div>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="grid g4">
      <div class="stat"><div class="k">事件</div><div class="v blue">{{ outbox.length }}</div><div class="d">after 游标 + limit</div></div>
      <div class="stat"><div class="k">待确认</div><div class="v amber">{{ outbox.filter(e => !e.ackedAt).length }}</div><div class="d">重复 ack 幂等</div></div>
      <div class="stat"><div class="k">有依赖</div><div class="v violet">{{ outbox.filter(e => e.dependsOn.length).length }}</div><div class="d">乱序暂存</div></div>
      <div class="stat"><div class="k">审计条目</div><div class="v green">{{ audit.length }}</div><div class="d">禁 UPDATE / DELETE</div></div>
    </div>

    <div class="grid g2" style="margin-top:16px">
      <div>
        <div class="card">
          <div class="card-head"><h2>本地 outbox</h2><span class="hint">event_id 唯一 · depends_on 因果</span></div>
          <table class="tbl">
            <thead><tr><th>seq</th><th>topic</th><th>eventId</th><th>依赖</th><th>状态</th><th></th></tr></thead>
            <tbody>
              <tr v-for="e in outbox" :key="e.seq">
                <td class="num">{{ e.seq }}</td><td>{{ topicOf(e) }}</td>
                <td class="mono">{{ eventIdOf(e).slice(0, 14) }}</td><td class="num">{{ e.dependsOn.length }}</td>
                <td><span class="tag" :class="e.ackedAt ? 'green' : 'amber'">{{ e.ackedAt ? '已确认' : '待确认' }}</span></td>
                <td><button v-if="!e.ackedAt" class="btn sm" type="button" @click="ack(eventIdOf(e))">ack</button></td>
              </tr>
              <tr v-if="!outbox.length"><td colspan="6" class="empty">暂无事件</td></tr>
            </tbody>
          </table>
          <div class="notice blue" style="margin-top:12px"><b>脱敏</b>：正文只放 ID / 哈希 / 版本 / 时间；成绩、评语、公式全文、学生信息一律不进事件。</div>
        </div>

        <div class="card">
          <div class="card-head"><h2>双人复核</h2><span class="hint">同一 operation 需两个不同 reviewer 同意</span></div>
          <div class="field"><label>operationId<input v-model="operationId" class="inp mono" placeholder="op-xxxx" /></label></div>
          <div class="bar" style="height:auto"><button class="btn sm" type="button" :disabled="!operationId" @click="status">查询状态</button></div>
          <div v-if="reviewStatus" class="notice blue" style="margin-top:10px">{{ reviewStatus.operationId }} → {{ reviewStatus.status }}</div>
          <div class="field" style="margin-top:12px"><label>理由<textarea v-model="reason" placeholder="审批理由（不写密钥/凭据）"></textarea></label></div>
          <div class="bar" style="height:auto"><button class="btn primary sm" type="button" @click="decide(true)">同意</button><button class="btn sm" type="button" @click="decide(false)">反对</button></div>
        </div>
      </div>

      <div>
        <div class="card">
          <div class="card-head"><h2>审计日志</h2><span class="hint">仅 Dean / SchoolAdmin 可见</span></div>
          <table class="tbl">
            <thead><tr><th>时间</th><th>动作</th><th>对象</th><th>操作人</th><th>哈希</th></tr></thead>
            <tbody>
              <tr v-for="a in audit" :key="a.auditId">
                <td class="tiny">{{ a.createdAt.slice(0, 16) }}</td><td>{{ a.action }}</td><td class="mono">{{ a.subject.slice(0, 14) }}</td>
                <td>{{ a.actor }}</td><td class="mono">{{ a.payloadHash.slice(0, 12) }}</td>
              </tr>
              <tr v-if="!audit.length"><td colspan="5" class="empty">暂无审计记录</td></tr>
            </tbody>
          </table>
        </div>
      </div>
    </div>
  </section>
</template>
