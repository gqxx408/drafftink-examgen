<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type Repo } from '../api'

const props = defineProps<{ schoolId: string }>()
const health = ref<{ status: string; service: string; schemaVersion: number } | null>(null)
const repos = ref<Repo[]>([])
const error = ref('')

async function load() {
  error.value = ''
  try {
    health.value = await api.health()
    repos.value = await api.repos.list(props.schoolId)
  } catch (e) {
    error.value = (e as Error).message
  }
}

onMounted(load)
defineExpose({ load })
</script>

<template>
  <section>
    <div class="bar">
      <h2>服务状态</h2>
      <button type="button" @click="load">刷新</button>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
    <div v-else-if="health" class="cards">
      <div class="card">
        <span class="label">health</span>
        <strong :class="health.status === 'ok' ? 'ok' : 'error'">{{ health.status }}</strong>
      </div>
      <div class="card">
        <span class="label">service</span>
        <strong>{{ health.service }}</strong>
      </div>
      <div class="card">
        <span class="label">schemaVersion</span>
        <strong>{{ health.schemaVersion }}</strong>
      </div>
      <div class="card">
        <span class="label">题库数</span>
        <strong>{{ repos.length }}</strong>
      </div>
    </div>
    <p class="hint">数据域固定为 schoolId={{ schoolId }}；所有请求由后端强制行级过滤。</p>
  </section>
</template>
