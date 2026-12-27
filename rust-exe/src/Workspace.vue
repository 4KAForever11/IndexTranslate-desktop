<script setup lang="ts">
import { defineAsyncComponent, computed, nextTick, onMounted, reactive, ref, watch } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import { ArrowLeftRight, ImagePlus, Copy, Eraser, Square, Play, X, PlugZap, Link } from '@lucide/vue'
const Glossary = defineAsyncComponent(() => import('./Glossary.vue'))
const History = defineAsyncComponent(() => import('./History.vue'))
import ProxyPanel from './ProxyPanel.vue'
const Batch = defineAsyncComponent(() => import('./Batch.vue'))
import {encode,thumbnail} from './images'
import { library, warning, update, enabled, conflicts } from './library'
import { languages, styles } from './catalog.json'

const props = defineProps<{ tab: string }>()
const visited = reactive(new Set<string>())
watch(() => props.tab, tab => visited.add(tab), { immediate: true })
const emit=defineEmits<{translate:[]}>()
const models = ['Index-Translate-35B-A3B','Index-Translate-9B','Index-Translate-2B','Index-Nailong-9B']
const labels = ['35B · 旗舰','9B · 均衡','2B · 极速','9B · 长文']
const prefs = reactive({
  source:'auto', target:'zh', model:models[0], style:'plain', group:'*',
  endpoint:'', customModel:'', stream:true, fallback:true, firstSeconds:5,
  cache:true, days:7, capacity:10000, timeout:120, temperature:0, historyLimit:500
})
try { Object.assign(prefs, JSON.parse(localStorage.getItem('preferences') || '{}')) } catch { /* defaults */ }
watch(prefs, () => localStorage.setItem('preferences', JSON.stringify(prefs)))
const key = ref(''), instruction = ref(''), source = ref(''), result = ref(''), image = ref('')
const maxTokens = ref<number | ''>(''), imageInput = ref<HTMLInputElement>(), output = ref<HTMLTextAreaElement>()
const status = ref('就绪'), running = ref(''), terms = ref<string[]>([]), test = ref(''), testing = ref(false)
const limit = computed(() => prefs.model === models[3] ? 96000 : 12000)
const count = computed(() => Array.from(source.value).length)
const customReady = computed(() => !!(prefs.endpoint.trim() && prefs.customModel.trim()))
const overlap = computed(() => terms.value.filter(t=>conflicts.value.has(t.split('→')[0].toLowerCase())))
watch(enabled, groups => {
  if (prefs.group && prefs.group !== '*' && !groups.includes(prefs.group)) prefs.group = '*'
})
onMounted(() => update())

function editSource(event: Event){
  const el = event.target as HTMLTextAreaElement
  if (Array.from(el.value).length > limit.value) {
    el.value = Array.from(el.value).slice(0,limit.value).join('')
    status.value = '已达输入上限'
  }
  source.value = el.value
}
function swap(){
  if (prefs.source === 'auto') return
  ;[prefs.target, prefs.source] = [prefs.source,prefs.target]
  if (result.value && !image.value) [source.value,result.value] = [result.value,source.value]
}
const showUrl = ref(false), url = ref(''), downloading = ref(false)
async function download(){
  if (downloading.value || running.value) return
  downloading.value=true
  try {
    const data = await invoke<ArrayBuffer>('fetch_image',{url:url.value})
    await loadImage(new Blob([data]))
    showUrl.value=false
    url.value=''
  } catch(e) { status.value=String(e) }
  finally { downloading.value=false }
}
async function loadImage(file?: Blob) {
  if (!file || running.value) return
  try {
    const encoded=await encode(file)
    if(running.value)return
    image.value = encoded
    status.value = '图片已就绪'
    if (prefs.model === models[3]) prefs.model = models[0]
  } catch { status.value = '无法读取图片' }
  if (imageInput.value) imageInput.value.value = ''
}
interface Result { model:string; terms:string[]; text:string; cached:boolean; cacheError?:boolean; historyError?:boolean }
function restore(row:{source:string;target:string;model:string;text:string;result:string;thumb:string},again:boolean){
  if(running.value)return
  prefs.source=row.source
  prefs.target=row.target
  const available=models.includes(row.model)||row.model===prefs.customModel
  if(available)prefs.model=models.includes(row.model)?row.model:'custom'
  source.value=row.text
  result.value=row.result
  image.value=row.thumb||''
  terms.value=[]
  status.value=available?'已回填':'历史模型未配置，请重新选择'
  emit('translate')
  if(again&&available)translate()
}
function request(probe:boolean){
  const custom = probe || prefs.model === 'custom'
  const style = styles.find(s=>s.id===prefs.style)?.text
  return {...prefs, custom, model:custom ? prefs.customModel.trim() : prefs.model,
    key:custom ? key.value : '', endpoint:custom ? prefs.endpoint.trim() : '',
    text:probe ? 'Hello' : source.value, image:probe ? '' : image.value,
    instruction:probe ? '' : [style,instruction.value.trim()].filter(Boolean).join('\n'),
    maxTokens:prefs.model===models[3] && maxTokens.value || null,
    ...(probe ? {target:'zh',source:'en',cache:false,group:'',timeout:20} : {})}
}
async function probe(){
  const start = performance.now()
  test.value = '连接中…'
  testing.value = true
  try {
    await invoke('translate',{id:'probe',request:request(true),events:new Channel()})
    test.value = '连接成功 · '+Math.round(performance.now()-start)+' ms'
  } catch(e) { test.value=String(e) }
  finally { testing.value=false }
}
async function translate(){
  if (running.value || downloading.value || (!source.value.trim()&&!image.value)) return
  if (count.value>limit.value) {status.value='超过当前模型输入上限，请分段或切换长文模型';return}
  const id = String(Date.now())
  running.value = id
  status.value = '正在连接…'
  result.value = ''
  terms.value = []
  const events = new Channel<{delta?:string;model?:string;terms?:string[]}>()
  events.onmessage = async event => {
    if (running.value !== id) return
    if (event.model) status.value = '翻译中 · '+event.model
    if (event.terms) terms.value = event.terms
    if (event.delta) {
      const box = output.value!
      const follow = box.scrollHeight-box.scrollTop-box.clientHeight < 40
      result.value += event.delta
      await nextTick()
      if (follow) box.scrollTop=box.scrollHeight
    }
  }
  try {
    const answer = await invoke<Result>('translate',{id,request:{...request(false),thumbnail:await thumbnail(image.value)},events})
    result.value = answer.text
    terms.value = answer.terms
    status.value = (answer.cached ? '缓存命中' : answer.cacheError ? '完成，缓存写入失败' : '完成')+' · '+answer.model
    if(answer.historyError)status.value+=' · 历史写入失败'
  } catch(e) { status.value = String(e) }
  finally { running.value=''; await update() }
}
async function copy(){
  try { await navigator.clipboard.writeText(result.value); status.value='已复制' }
  catch { output.value?.select(); status.value='复制失败，已选中译文' }
}
</script>

<template>
  <p v-if="warning" class="warn">{{warning}}</p>
  <div v-show="tab==='术语表'"><Glossary v-if="visited.has('术语表')"/></div>
  <History v-if="visited.has('历史')" :active="tab==='历史'" :busy="!!running" @load="restore"/>
  <div v-show="tab==='翻译'||tab==='批量'">
    <fieldset :disabled="!!running">
      <div class="bar">
        <select v-model="prefs.source" aria-label="源语言">
          <option value="auto">自动检测</option>
          <option v-for="[k,v] in languages" :key="k" :value="k">{{v}}</option>
        </select>
        <button @click="swap" title="交换语言" :disabled="prefs.source==='auto'"><ArrowLeftRight/></button>
        <select v-model="prefs.target" aria-label="目标语言">
          <option v-for="[k,v] in languages" :key="k" :value="k">{{v}}</option>
        </select>
        <select aria-label="模型" v-model="prefs.model">
          <option v-for="(m,i) in models" :key="m" :value="m" :disabled="i===3&&!!image&&tab==='翻译'">{{labels[i]}}</option>
          <option v-if="customReady || prefs.model==='custom'" value="custom">备用 · {{prefs.customModel || '未配置'}}</option>
        </select>
        <select aria-label="术语" v-model="prefs.group">
          <option value="*">已启用术语</option><option value="">不使用术语</option>
          <option v-for="g in enabled" :key="g">{{g}}</option>
        </select>
      </div>
      <div class="bar">
        <select v-model="prefs.style" aria-label="风格"><option v-for="s in styles" :key="s.id" :value="s.id">{{s.name}}</option></select>
        <input class="grow" v-model="instruction" placeholder="可选指令"/>
        <input v-if="prefs.model===models[3]" type="number" min="1" max="131072" placeholder="max_tokens" v-model="maxTokens"/>
      </div>
    </fieldset>
    <div v-show="tab==='批量'"><Batch v-if="visited.has('批量')" :active="tab==='批量'" :options="()=>({...request(false),text:'',image:'',key:key,endpoint:prefs.endpoint.trim()})"/></div>
    <div v-show="tab==='翻译'" class="editors">
      <section @dragover.prevent @drop.prevent="loadImage($event.dataTransfer?.files[0])">
        <div class="top"><strong>原文</strong>
          <input ref="imageInput" type="file" hidden accept="image/*" @change="loadImage(imageInput?.files?.[0])">
          <button title="打开图片" :disabled="!!running" @click="imageInput?.click()"><ImagePlus/></button>
          <button title="图片网址" :disabled="!!running || downloading" @click="showUrl=!showUrl"><Link/></button>
          <button title="清空" :disabled="!!running" @click="image=source=result='';terms=[];status='就绪'"><Eraser/></button>
        </div>
        <form v-if="showUrl" class="preview" @submit.prevent="download">
          <input class="grow" type="url" required v-model="url" placeholder="图片网址">
          <button :disabled="downloading || !!running">{{downloading?'加载中':'载入'}}</button>
        </form>
        <div class="preview" v-if="image"><img :src="image" alt="待译图片"><button title="移除图片" :disabled="!!running" @click="image=''"><X/></button></div>
        <textarea :value="source" @input="editSource" :readonly="!!running" @keydown.ctrl.enter.prevent="translate"
          @paste="loadImage($event.clipboardData?.files[0])" :placeholder="image ? '参考文本或关注内容' : '输入或粘贴原文…'" aria-label="原文" />
        <small :class="{warn:count>limit}">{{count.toLocaleString()}} 字 · 上限 {{limit.toLocaleString()}}</small>
      </section>
      <section>
        <div class="top"><strong>译文</strong><button @click="copy" title="复制译文" :disabled="!result"><Copy/></button></div>
        <textarea readonly ref="output" :value="result" placeholder="等待翻译" aria-label="译文"/>
        <small role="status">{{status}}</small>
      </section>
    </div>
    <div v-show="tab==='翻译'" class="bar">
      <button class="primary" :disabled="!!running||(!source.trim()&&!image)||count>limit" @click="translate"><Play/>翻译</button>
      <button :disabled="!running" @click="invoke('cancel',{id:running})"><Square/>停止</button>
      <span v-if="overlap.length && prefs.group==='*'" class="warn">跨组冲突 · {{overlap.join('、')}}</span>
      <span v-else-if="terms.length">{{terms.join('、')}}</span>
    </div>
  </div>

  <div v-show="tab==='设置'" class="settings">
    <h2>备用端点</h2>
    <fieldset class="bar" :disabled="testing">
      <input class="grow" placeholder="https://…/v1" v-model="prefs.endpoint"/>
      <input placeholder="备用模型" v-model="prefs.customModel"/>
      <input type="password" placeholder="密钥（仅本次）" v-model="key" autocomplete="off"/>
      <button @click="probe" :disabled="!customReady"><PlugZap/>测试备用模型</button>
    </fieldset>
    <p>{{test}}</p>
    <h2>翻译</h2>
    <div class="bar">
      <label><input type="checkbox" v-model="prefs.stream">流式输出</label>
      <label><input type="checkbox" v-model="prefs.fallback">模型自动降级</label>
      <label>首字等待（秒）<input type="number" v-model="prefs.firstSeconds" min="0" max="600"></label>
      <label>超时（秒）<input type="number" v-model="prefs.timeout" min="1" max="3600"></label>
      <label>温度<input type="number" v-model="prefs.temperature" min="0" step="0.1" max="2"></label>
    </div>
    <label>历史保留条数<input v-model="prefs.historyLimit" type="number" min="0"></label>
    <ProxyPanel :active="tab==='设置'" :endpoint="prefs.endpoint" :model="prefs.customModel" :secret="key" :first-seconds="prefs.firstSeconds"/>
    <h2>翻译缓存</h2>
    <div class="bar">
      <label><input type="checkbox" v-model="prefs.cache">启用</label>
      <label>保留天数<input type="number" v-model="prefs.days" min="0"></label>
      <label>最大条数<input type="number" v-model="prefs.capacity" min="0"></label>
      <button @click="update({op:'clearCache'})">清空缓存</button>
      <span>{{library.entries}} 条 · 命中 {{library.hits}} / {{library.lookups}}</span>
    </div>
  </div>
</template>
