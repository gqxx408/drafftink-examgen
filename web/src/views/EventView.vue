<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type AuditRecord, type OutboxEvent } from '../api'

const props = defineProps<{ schoolId: string }>()
const outbox = ref<OutboxEvent[]>([])
const audit = ref<AuditRecord[]>([])
const error = ref('')
const info = ref('')

async function load() {
  error.value = ''
  try {
    ;[outbox.value, audit.value] = await Promise.all([
      api.events.outbox(props.schoolId, 0, 50),
      api.audit(props.schoolId, 50),
    ])
  } catch (e) {
    error.value = (e as Error).message
  }
}
onMounted(load)

async function ack(eventId: string) {
  error.value = ''
  try {
    const r = await api.events.ack(props.schoolId, eventId)
    info.value = r.firstAck ? `已确认 ${eventId}` : `${eventId} 此前已确认`
    await load()
  } catch (e) {
    error.value = (e as Error).message
  }
}

function topicOf(e: OutboxEvent): string {
  return e.envelope?.topic ?? ''
}
function eventIdOf(e: OutboxEvent): string {
  return e.envelope?.eventId ?? ''
}
</script>

<template>
  <section>
    <div class="bar"><h2>事件与审计</h2><button type="button" @click="load">刷新</button></div>
    <p class="hint">事件正文只放 ID 与哈希；审计为 append-only，payload 只记哈希。审计仅 Dean / SchoolAdmin 可见。</p>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="info" class="ok">{{ info }}</p>

    <h3>Outbox（待确认）</h3>
    <table>
      <thead><tr><th>seq</th><th>topic</th><th>eventId</th><th>依赖</th><th>确认</th><th>操作</th></tr></thead>
      <tbody>
        <tr v-for="e in outbox" :key="e.seq">
          <td>{{ e.seq }}</td>
          <td>{{ topicOf(e) }}</td>
          <td><code>{{ eventIdOf(e).slice(0, 16) }}</code></td>
          <td>{{ e.dependsOn.length }}</td>
          <td>{{ e.ackedAt ? '已确认' : '待确认' }}</td>
          <td><button v-if="!e.ackedAt" type="button" @click="ack(eventIdOf(e))">ack</button></td>
        </tr>
        <tr v-if="!outbox.length"><td colspan="6" class="empty">暂无事件</td></tr>
      </tbody>
    </table>

    <h3>审计日志</h3>
    <table>
      <thead><tr><th>时间</th><th>动作</th><th>对象</th><th>操作人</th><th>payload 哈希</th></tr></thead>
      <tbody>
        <tr v-for="a in audit" :key="a.auditId">
          <td>{{ a.createdAt }}</td>
          <td>{{ a.action }}</td>
          <td>{{ a.subject }}</td>
          <td>{{ a.actor }}</td>
          <td><code>{{ a.payloadHash.slice(0, 16) }}</code></td>
        </tr>
        <tr v-if="!audit.length"><td colspan="5" class="empty">暂无审计记录</td></tr>
      </tbody>
    </table>
  </section>
</template>
