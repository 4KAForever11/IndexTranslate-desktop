<script setup lang="ts">
import { invoke, isTauri } from '@tauri-apps/api/core'
import { ref, reactive, watch, onMounted, onUnmounted } from 'vue'
import { Power, RefreshCw } from '@lucide/vue'
const props = defineProps<{
  active: boolean
  endpoint: string
  model: string
  secret: string
  firstSeconds: number
}>()
const config = reactive({
  port: 8080,
  concurrency: 4,
  rate: 3,
  capacity: 2000,
  glossary: true,
  fallback: true,
  backup: false,
  auto: true,
})
try {
  Object.assign(config, JSON.parse(localStorage.getItem('proxy') || '{}'))
} catch {}
watch(config, () => localStorage.setItem('proxy', JSON.stringify(config)))
interface Stats {
  status: string
  port: number
  gate: { active: number; waiting: number; queue_wait_p95_ms: number }
  cache: { hits: number; entries: number; hit_rate: number }
}
const stats = ref<Stats>(),
  error = ref(''),
  busy = ref(false)
async function control(op: string) {
  if (busy.value || !isTauri()) return
  busy.value = true
  try {
    const options =
      op === 'start'
        ? {
            ...config,
            firstSeconds: props.firstSeconds,
            endpoint: config.backup ? props.endpoint : '',
            model: props.model,
            key: config.backup ? props.secret : '',
          }
        : undefined
    stats.value = await invoke('proxy', { op, options })
    if (op !== 'stats') error.value = ''
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
let timer: number
onMounted(() => {
  control(config.auto ? 'start' : 'stats')
  timer = window.setInterval(() => {
    if (props.active && stats.value?.status === 'ok') control('stats')
  }, 3000)
})
onUnmounted(() => clearInterval(timer))
</script>
<template>
  <h2>本地代理</h2>
  <div class="bar">
    <strong>http://127.0.0.1:{{ config.port }}/v1</strong>
    <button :disabled="busy" @click="control(stats?.status === 'ok' ? 'stop' : 'start')">
      <Power />{{ stats?.status === 'ok' ? '停止代理' : '启动代理' }}
    </button>
    <button @click="control('stats')" title="刷新统计"><RefreshCw /></button>
    <label><input type="checkbox" v-model="config.auto" />启动时自动开启</label>
    <button @click="control('clear')">清空代理缓存</button>
  </div>
  <p class="warn" v-if="error">{{ error }}</p>
  <div v-if="stats?.status === 'ok'" class="bar">
    运行中 · 在途 {{ stats.gate.active }} · 等待 {{ stats.gate.waiting }} · 排队 P95
    {{ stats.gate.queue_wait_p95_ms }} ms · 缓存 {{ stats.cache.entries }} 条 · 命中
    {{ (stats.cache.hit_rate * 100).toFixed(1) }}%
  </div>
  <fieldset :disabled="stats?.status === 'ok'" class="bar">
    <label>端口<input type="number" min="1" max="65535" v-model="config.port" /></label>
    <label>最大并发<input type="number" min="1" max="64" v-model="config.concurrency" /></label>
    <label>每秒请求<input type="number" min="0" step="0.5" v-model="config.rate" /></label>
    <label>缓存条数<input type="number" min="0" v-model="config.capacity" /></label>
    <label><input type="checkbox" v-model="config.glossary" />注入术语表</label>
    <label><input type="checkbox" v-model="config.fallback" />模型自动降级</label>
    <label
      ><input type="checkbox" v-model="config.backup" :disabled="!config.fallback" />降级后使用备用端点</label
    >
  </fieldset>
</template>
