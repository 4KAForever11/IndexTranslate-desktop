<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { ref, watch, onUnmounted } from 'vue'
import { Trash2, Undo2, RotateCw, ChevronRight, ChevronLeft } from '@lucide/vue'
const props = defineProps<{ active: boolean; busy: boolean }>()
interface Entry {
  id: number
  ts: string
  source: string
  target: string
  model: string
  kind: string
  thumb: string
  text: string
  result: string
  elapsed: number
  process: string
}
const emit = defineEmits<{ load: [entry: Entry, again: boolean] }>()
const records = ref<Entry[]>([]),
  count = ref(0),
  keyword = ref(''),
  page = ref(0),
  error = ref('')
let generation = 0,
  timer: number
function turn(delta: number) {
  page.value += delta
  refresh()
}
async function refresh(op = 'list', id = 0) {
  if (op === 'clear' && !confirm('清空全部翻译历史？')) return
  const current = ++generation
  try {
    const data = await invoke<{ rows: Entry[]; count: number }>('history', {
      op,
      id,
      keyword: keyword.value,
      page: page.value,
    })
    if (current !== generation) return
    count.value = data.count
    records.value = data.rows
    if (!data.rows.length && page.value) {
      page.value--
      await refresh()
    }
  } catch (e) {
    error.value = String(e)
  }
}
watch(
  () => props.active,
  (active) => {
    if (active) refresh()
  },
  { immediate: true },
)
watch(keyword, () => {
  clearTimeout(timer)
  timer = window.setTimeout(() => {
    page.value = 0
    refresh()
  }, 200)
})
onUnmounted(() => clearTimeout(timer))
</script>
<template>
  <div v-show="active">
    <div class="bar">
      <input class="grow" type="search" v-model="keyword" placeholder="搜索原文、译文或来源进程" />
      <span>{{ count }} 条</span
      ><button
        title="上一页"
        :disabled="!page"
        @click="turn(-1)"
      >
        <ChevronLeft />
      </button>
      <span>{{ page + 1 }}</span><button
        title="下一页"
        :disabled="(page + 1) * 30 >= count"
        @click="turn(1)"
      >
        <ChevronRight />
      </button>
      <button @click="refresh('clear')">清空历史</button>
    </div>
    <p v-if="error" class="warn">{{ error }}</p>
    <section v-if="!records.length" class="row">暂无记录</section>
    <section class="record" v-for="r in records" :key="r.id">
      <div class="bar">
        <span class="grow"
          >{{ r.ts.replace('T', ' ') }} · {{ r.source }} → {{ r.target }} · {{ r.model }} · {{ r.elapsed }} ms
          {{ r.process }}</span
        >
        <button :disabled="busy" @click="emit('load', r, false)" title="回填"><Undo2 /></button>
        <button :disabled="busy" @click="emit('load', r, true)" title="再次翻译"><RotateCw /></button>
        <button @click="refresh('delete', r.id)" title="删除记录"><Trash2 /></button>
      </div>
      <div class="pair">
        <span><img v-if="r.thumb" :src="r.thumb" alt="图片缩略图" />{{ r.text }}</span
        ><span>{{ r.result }}</span>
      </div>
    </section>
  </div>
</template>
