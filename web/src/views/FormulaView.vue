<script setup lang="ts">
import { ref } from 'vue'
import { api } from '../api'

const latex = ref('')
const normalized = ref('')
const predicted = ref('')
const evaluation = ref<{
  expected: string
  predicted: string
  exactMatch: boolean
  editDistance: number
  tier: 'auto_filled' | 'needs_review' | 'empty'
} | null>(null)
const error = ref('')

async function normalize() {
  error.value = ''
  try {
    normalized.value = (await api.formula.normalize(latex.value)).latex
  } catch (e) {
    error.value = (e as Error).message
  }
}

async function evaluate() {
  error.value = ''
  evaluation.value = null
  try {
    evaluation.value = await api.formula.evaluate(normalized.value || latex.value, predicted.value)
  } catch (e) {
    error.value = (e as Error).message
  }
}

const tierLabel: Record<string, string> = {
  auto_filled: '可自动确认（仍需教师点确认）',
  needs_review: '建议核对（ED < 0.1）',
  empty: '需手动输入或重拍（ED ≥ 0.1）',
}
</script>

<template>
  <section>
    <div class="bar"><h2>公式校对</h2></div>
    <p class="hint">OCR 只产占位；这里做归一化与三档判定，人工确认后才由服务端生成 FormulaAsset（带 reviewed_by）。</p>
    <p v-if="error" class="error">{{ error }}</p>

    <h3>归一化（norm_latex）</h3>
    <div class="bar">
      <label>LaTeX <input v-model="latex" placeholder="\frac{1}{2}" style="min-width: 320px" /></label>
      <button type="button" @click="normalize">归一化</button>
    </div>
    <p v-if="normalized">结果：<code>{{ normalized }}</code></p>

    <h3>三档判定</h3>
    <div class="bar">
      <label>预期（真值） <input v-model="predicted" placeholder="对照 LaTeX" style="min-width: 260px" /></label>
      <button type="button" :disabled="!latex" @click="evaluate">判定</button>
    </div>
    <div v-if="evaluation" class="cards">
      <div class="card"><span class="label">档位</span><strong>{{ tierLabel[evaluation.tier] }}</strong></div>
      <div class="card"><span class="label">EM</span><strong>{{ evaluation.exactMatch ? '1' : '0' }}</strong></div>
      <div class="card"><span class="label">ED</span><strong>{{ evaluation.editDistance.toFixed(4) }}</strong></div>
    </div>
  </section>
</template>
