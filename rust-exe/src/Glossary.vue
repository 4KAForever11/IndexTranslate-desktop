<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import Papa from 'papaparse'
import { Pencil, Plus, Trash2, Download, Upload, Check } from '@lucide/vue'
import { library, update, enabled, conflicts, warning } from './library'

const group = ref('默认'), name = ref(''), lines = ref(''), filter = ref('')
const plural = ref(false), past = ref(false)
const forms = ref<string[] | null>(null)
const file = ref<HTMLInputElement>()
const terms = computed(() => library.value.terms.filter(t => t[0] === group.value))
const visible = computed(() => terms.value.filter(t => t.slice(1).join(' ').toLowerCase().includes(filter.value.toLowerCase())))
const entries = computed(() => lines.value.split(/\r?\n/).map(l => l.trim()).filter(l => l && !l.startsWith('#')).map(l => {
  const [k, v = ''] = l.split(/(?:=>|->|→|=|:|：|\t)(.*)/)
  return [k.trim(), v.trim()]
}).filter(([key]) => key))
watch(group, () => { lines.value = ''; filter.value = '' })
watch(() => library.value.groups, groups => {
  if (!groups.some(g => g[0] === group.value)) group.value = groups[0]?.[0] || '默认'
}, {immediate:true})
watch(() => entries.value[0]?.[0], async term => {
  const result = term ? await invoke<string[] | null>('suggest', {term}) : null
  if (term === entries.value[0]?.[0]) forms.value = result
})
async function change(op:string) {
  const value = name.value.trim()
  if (op === 'create' || op === 'rename') {
    if (!value || value === '*') return
    if (await update({op, name:op === 'create' ? value : group.value, new:value})) {
      group.value = value
      name.value = ''
    }
  } else if (confirm((op === 'remove' ? '删除分组及所有术语' : '清空分组')+'「'+group.value+'」？')) {
    await update({op,name:group.value})
  }
}
async function save() {
  if (await update({op:'save',name:group.value,entries:entries.value,plural:plural.value,past:past.value})) lines.value=''
}
async function loadFile(){
  const input = file.value!
  const selected = input.files?.[0]
  input.value = ''
  if (!selected) return
  const target = group.value
  try {
    const bytes = new Uint8Array(await selected.arrayBuffer())
    const encoding = bytes[0]===255 && bytes[1]===254 ? 'utf-16le' :
      bytes[0]===254 && bytes[1]===255 ? 'utf-16be' : 'utf-8'
    let text: string
    try { text = new TextDecoder(encoding,{fatal:true}).decode(bytes) }
    catch { text = new TextDecoder('gbk',{fatal:true}).decode(bytes) }
    if (/\.csv$/i.test(selected.name)) {
      const csv = Papa.parse<string[]>(text,{delimiter:',',skipEmptyLines:true})
      if (csv.errors.length) throw new Error('CSV 格式无效')
      const pairs = csv.data.filter(row=>row.length>=2 && row[0].trim()).map(row=>row.slice(0,2))
      if (pairs.length) {
        await update({op:'save',name:target,entries:pairs,plural:plural.value,past:past.value})
        return
      }
    }
    if (group.value === target) lines.value=text
  } catch (e) { warning.value='导入失败 · '+String(e) }
}
function download() {
  const a = document.createElement('a')
  a.href = URL.createObjectURL(new Blob([terms.value.map(t => t.slice(1).join('\t')).join('\n')], {type:'text/plain;charset=utf-8'}))
  a.download = group.value + '.tsv'
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 1000)
}
</script>
<template>
  <div class="bar">
    <select aria-label="分组" v-model="group"><option v-for="[g] in library.groups" :key="g">{{g}}</option></select>
    <label><input type="checkbox" :checked="enabled.includes(group)" @change="update({op:'enable',name:group,enabled:!enabled.includes(group)})"/>启用</label>
    <input v-model="name" placeholder="分组名称" @keyup.enter="change('create')"/>
    <button title="新建分组" :disabled="!name.trim()" @click="change('create')"><Plus/></button>
    <button title="重命名分组" :disabled="!name.trim()" @click="change('rename')"><Pencil/></button>
    <button title="删除分组" @click="change('remove')"><Trash2/></button>
  </div>
  <textarea class="terms" v-model="lines" placeholder="术语 → 译法" rows="3" />
  <div class="bar">
    <label><input type="checkbox" v-model="plural">复数 {{forms?.[0]}}</label>
    <label><input type="checkbox" v-model="past">过去式 {{forms?.[1]}}</label>
    <button class="primary" @click="save" :disabled="!entries.length"><Check/>保存 {{entries.length || ''}}</button>
    <input type="file" hidden ref="file" accept=".txt,.tsv,.csv" @change="loadFile">
    <button @click="file?.click()"><Upload/>导入</button>
    <button @click="download" :disabled="!terms.length"><Download/>导出</button>
  </div>
  <div class="bar">
    <input v-model="filter" type="search" placeholder="搜索术语或译法"/>
    <span>{{visible.length}} 条</span>
    <button :disabled="!terms.length" @click="change('clear')">清空分组</button>
  </div>
  <section>
    <div v-if="!visible.length" class="row">暂无术语</div>
    <div v-for="[g,k,v] in visible" :key="k" class="entry">
      <span>{{k}} <small v-if="enabled.includes(g) && conflicts.has(k.toLowerCase())" class="warn">跨组冲突</small></span>
      <span>{{v}}</span>
      <button title="编辑译法" @click="lines=k+'\t'+v"><Pencil/></button>
      <button title="删除术语" @click="update({op:'delete',name:g,term:k})"><Trash2/></button>
    </div>
  </section>
</template>
