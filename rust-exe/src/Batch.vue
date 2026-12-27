<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke, Channel } from '@tauri-apps/api/core'
import {
  FilePlus,
  FolderOpen,
  Pause,
  Play,
  Square,
  Download,
  Pencil,
  Trash2,
  RotateCw,
  Upload,
} from '@lucide/vue'
import Papa from 'papaparse'
import { parseDocument, decode, pdfText, exportJob, type Unit, type Snapshot } from './documents'
import { encode, thumbnail } from './images'

const props = defineProps<{
  active: boolean
  options: () => { model: string; custom: boolean; endpoint: string; key: string }
}>()
const data = ref<Snapshot>({ jobs: [], id: '', items: [], original: '' })
const job = computed(() => data.value.jobs.find((j) => j.id === data.value.id))
const input = ref<HTMLInputElement>(),
  folder = ref<HTMLInputElement>(),
  review = ref<HTMLInputElement>()
const filter = ref(''),
  format = ref('dual'),
  message = ref(''),
  busy = ref(false),
  running = ref('')
const edit = ref(-1),
  draft = ref(''),
  partial = ref(''),
  current = ref(-1)
const visible = computed(() =>
  data.value.items.filter(
    (u) => !filter.value || (filter.value === 'warn' ? u.warn : u.status === filter.value),
  ),
)
const labels: Record<string, string> = {
  pending: '待翻译',
  running: '翻译中',
  paused: '已暂停',
  failed: '失败',
  done: '完成',
}
const preview = ref<HTMLDialogElement>(),
  large = ref('')
// Serialize view updates so a segment completion cannot undo a newer selection.
let updates = Promise.resolve()
function sync(op = 'list', extra: Record<string, unknown> = {}) {
  const target = op === 'list' ? undefined : data.value.id
  updates = updates
    .then(async () => {
      let result = await invoke<Snapshot>('jobs', { action: { op, id: target ?? data.value.id, ...extra } })
      if (!result.id && result.jobs.length) {
        result = await invoke<Snapshot>('jobs', { action: { op: 'list', id: result.jobs[0].id } })
      }
      if (data.value.id !== result.id) {
        edit.value = -1
        filter.value = ''
      }
      data.value = result
    })
    .catch((e) => {
      message.value = String(e)
    })
  return updates
}
async function select(id: string): Promise<void> {
  edit.value = -1
  filter.value = ''
  message.value = ''
  await sync('list', { id })
}
watch(
  () => props.active,
  (active) => {
    if (active) sync()
  },
  { immediate: true },
)
async function drop(event: DragEvent) {
  const transfer = event.dataTransfer
  if (!transfer || busy.value) return
  const entries = Array.from(transfer.items, (item) => item.webkitGetAsEntry())
  if (!entries.some((entry) => entry?.isDirectory)) return add(transfer.files)
  const files: File[] = []
  const readFile = (entry: FileSystemEntry) =>
    new Promise<File>((resolve, reject) => (entry as FileSystemFileEntry).file(resolve, reject))
  try {
    for (const entry of entries) {
      if (entry?.isFile) files.push(await readFile(entry))
      if (!entry?.isDirectory) continue
      const reader = (entry as FileSystemDirectoryEntry).createReader()
      while (true) {
        const children = await new Promise<FileSystemEntry[]>((resolve, reject) =>
          reader.readEntries(resolve, reject),
        )
        if (!children.length) break
        for (const child of children) if (child.isFile) files.push(await readFile(child))
      }
    }
    await add(files)
  } catch (e) {
    message.value = '读取文件夹失败 · ' + String(e)
  }
}
async function add(files: FileList | File[] | null | undefined, dir = false) {
  if (!files || busy.value) return
  const list = Array.from(files).filter((f) => !dir || f.webkitRelativePath.split('/').length === 2)
  if (input.value) input.value.value = ''
  if (folder.value) folder.value.value = ''
  busy.value = true
  message.value = '正在解析…'
  edit.value = -1
  filter.value = ''
  const errors: string[] = []
  const { key: _key, ...options } = props.options()
  const long = options.model === 'Index-Nailong-9B'
  const photos: File[] = []
  try {
    for (const file of list) {
      const kind = file.name.split('.').pop()?.toLowerCase() || ''
      if (/\.(png|jpe?g|bmp|webp|gif)$/i.test(file.name)) {
        photos.push(file)
        continue
      }
      if (!['md', 'txt', 'json', 'srt', 'vtt', 'pdf'].includes(kind)) continue
      try {
        const original = kind === 'pdf' ? await pdfText(file) : decode(await file.arrayBuffer())
        const items = parseDocument(original, kind, long)
        if (!items.length) throw new Error('没有可翻译的文字')
        await sync('create', { title: file.name, files: [file.name], kind, original, items, options })
      } catch (e) {
        errors.push(file.name + ' · ' + String(e))
      }
    }
    if (photos.length) {
      photos.sort((a, b) => a.name.localeCompare(b.name, 'zh', { numeric: true }))
      const items = []
      for (const file of photos) {
        try {
          const image = await encode(file)
          items.push({ image, label: file.name, file: file.name, meta: { thumb: await thumbnail(image) } })
        } catch {
          errors.push('图片读取失败 · ' + file.name)
        }
      }
      if (items.length) {
        if (long) {
          options.model = 'Index-Translate-35B-A3B'
          options.custom = false
          errors.push('长文模型不支持图片，图片任务已选用 35B')
        }
        await sync('create', {
          title: '图片组 · ' + items.length + ' 张',
          files: photos.map((f) => f.name),
          kind: 'image',
          items,
          options,
        })
      }
    }
    if (message.value === '正在解析…') message.value = errors.join(' / ')
  } finally {
    busy.value = false
  }
}
async function run(mode = 'pending') {
  const id = data.value.id
  if (!id || running.value) return
  running.value = id
  message.value = ''
  const events = new Channel<{ index: number; start?: boolean; delta?: string; end?: boolean }>()
  events.onmessage = (e) => {
    if (running.value !== id) return
    if (e.start) {
      current.value = e.index
      partial.value = ''
      if (data.value.id === id && data.value.items[e.index]) data.value.items[e.index].status = 'running'
    }
    if (e.delta) partial.value += e.delta
    if (e.end) {
      current.value = -1
      sync()
    }
  }
  try {
    await invoke('run_job', { id, request: props.options(), mode, events })
  } catch (e) {
    message.value = String(e)
  } finally {
    running.value = ''
    current.value = -1
    await sync()
  }
}
function startEdit(u: Unit) {
  if (u.status === 'running') return
  edit.value = u.index
  draft.value = u.result
}
async function save(u: Unit) {
  await sync('edit', { index: u.index, label: u.label, result: draft.value })
  edit.value = -1
}
async function show(u: Unit) {
  large.value = await invoke('jobs', { action: { op: 'image', id: data.value.id, index: u.index } })
  preview.value?.showModal()
}
async function output() {
  const selected = job.value
  if (!selected) return
  busy.value = true
  try {
    const snapshot = await invoke<Snapshot>('jobs', { action: { op: 'export', id: selected.id } })
    await exportJob(selected, snapshot, format.value)
    message.value = '已生成导出文件'
  } catch (e) {
    message.value = String(e)
  } finally {
    busy.value = false
  }
}
async function importReview() {
  const file = review.value?.files?.[0]
  if (!file) return
  review.value!.value = ''
  const id = data.value.id
  try {
    const text = decode(await file.arrayBuffer())
    const rows: { id: string; index: string | number; label: string; result: string }[] = /\.csv$/i.test(
      file.name,
    )
      ? (Papa.parse(text, { header: true, skipEmptyLines: true }).data as typeof rows)
      : JSON.parse(text)
    const used = new Set<number>()
    if (!Array.isArray(rows) || !rows.length || id !== data.value.id) throw Error('校对文件无效')
    const changes = rows
      .map((r) => {
        const index = Number(r.index)
        if (
          !Number.isInteger(index) ||
          used.has(index) ||
          r.id !== id ||
          r.label !== data.value.items[index]?.label ||
          typeof r.result !== 'string'
        )
          throw Error('任务、文件名或序号不匹配')
        used.add(index)
        return { index, label: r.label, result: r.result }
      })
      .filter((r) => r.result.trim())
    if (changes.length && confirm('回填 ' + changes.length + ' 条校对结果？'))
      await sync('review', { rows: changes })
  } catch (e) {
    message.value = String(e)
  }
}
function remove() {
  if (confirm('删除当前任务及全部分段？')) sync('delete')
}
</script>

<template>
  <div class="batch" @dragover.prevent @drop.prevent="drop">
    <div class="bar">
      <input
        type="file"
        hidden
        multiple
        ref="input"
        accept=".md,.txt,.srt,.vtt,.json,.pdf,image/*"
        @change="add(input?.files)"
      />
      <input type="file" hidden multiple webkitdirectory ref="folder" @change="add(folder?.files, true)" />
      <button :disabled="busy" @click="input?.click()"><FilePlus />添加文件</button>
      <button :disabled="busy" @click="folder?.click()" title="添加文件夹"><FolderOpen /></button>
      <button class="primary" :disabled="!job || busy || !!running" @click="run()"><Play />开始翻译</button>
      <button :disabled="!running || running !== data.id" @click="sync('pause')"><Pause />暂停</button>
      <button :disabled="!running || running !== data.id" @click="sync('stop')" title="停止任务">
        <Square />
      </button>
      <button :disabled="!job?.failed || !!running" @click="run('failed')"><RotateCw />重试失败</button>
      <button :disabled="!!running || !data.items.some((u) => u.warn)" @click="run('warn')">重翻告警</button>
      <button title="删除任务" :disabled="!job || running === data.id" @click="remove"><Trash2 /></button>
    </div>
    <p role="status" v-if="message">{{ message }}</p>
    <div class="workbench">
      <aside>
        <p v-if="!data.jobs.length">暂无批量任务</p>
        <button v-for="j in data.jobs" :key="j.id" :aria-pressed="data.id === j.id" @click="select(j.id)">
          <strong>{{ j.title }}</strong>
          <progress :value="j.done" :max="j.total"></progress>
          <span>{{ j.done }} / {{ j.total }} · 失败 {{ j.failed }} · {{ labels[j.status] }}</span>
        </button>
      </aside>
      <div v-if="job" class="units">
        <div>{{ job.model }} · {{ job.source }} → {{ job.target }}</div>
        <div class="bar">
          <select v-model="filter" aria-label="分段筛选">
            <option value="">全部分段</option>
            <option value="warn">占位符告警</option>
            <option v-for="(v, k) in labels" :key="k" :value="k">{{ v }}</option>
          </select>
          <select v-model="format" aria-label="导出方式">
            <option value="dual">双语对照</option>
            <option value="single">仅译文</option>
            <option value="json">校对 JSON</option>
            <option value="csv">校对 CSV</option>
          </select>
          <button :disabled="busy" @click="output"><Download />导出</button>
          <input type="file" hidden accept=".csv,.json" ref="review" @change="importReview" />
          <button :disabled="!!running" @click="review?.click()"><Upload />回填</button>
        </div>
        <section>
          <div class="unit"><b>位置</b><b>原文</b><b>译文</b><b>状态</b></div>
          <div v-for="u in visible" :key="u.index" class="unit">
            <span>{{ u.label }}</span>
            <img v-if="u.meta?.thumb" :src="u.meta.thumb" :alt="u.label" @click="show(u)" />
            <span v-else>{{ u.text }}</span>
            <div v-if="edit === u.index">
              <textarea aria-label="校对译文" rows="5" v-model="draft" />
              <div class="bar">
                <button :disabled="!draft.trim()" @click="save(u)">保存</button
                ><button @click="edit = -1">取消</button>
              </div>
            </div>
            <div
              v-else
              class="translation"
              @dblclick="startEdit(u)"
            >
              <span>{{ current === u.index && running === data.id ? partial : u.result }}</span>
              <button
                v-if="u.status !== 'running'"
                title="校对译文"
                @click="startEdit(u)"
              >
                <Pencil />
              </button>
            </div>
            <div>
              {{ labels[u.status] }}
              <button
                v-if="u.status === 'failed'"
                title="重试此分段"
                :disabled="!!running"
                @click="run('one:' + u.index)"
              >
                <RotateCw />
              </button>
              <button
                v-if="u.status === 'paused'"
                title="继续分段"
                @click="sync('resume', { index: u.index })"
              >
                <Play />
              </button>
              <button
                v-else-if="u.status !== 'done'"
                title="暂停分段"
                @click="sync('hold', { index: u.index })"
              >
                <Pause />
              </button>
              <span class="warn">{{ u.error || u.warn }}</span>
            </div>
          </div>
        </section>
      </div>
      <p v-else>支持图片、TXT、Markdown、SRT、VTT、JSON 和 PDF</p>
    </div>
    <dialog ref="preview" @click="preview?.close()"><img :src="large" alt="原图" /></dialog>
  </div>
</template>
