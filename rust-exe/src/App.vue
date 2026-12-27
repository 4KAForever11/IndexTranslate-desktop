<script setup lang="ts">
import { onMounted, ref, version } from 'vue'
import { CircleAlert, CircleCheck, Cpu, Layers, Monitor, Moon, RefreshCw, Sun } from '@lucide/vue'
import icon from '../../assets/icon.png'
import { readRuntime, type RuntimeInfo } from './runtime'
import Workspace from './Workspace.vue'
import { Languages, BookOpen, Settings, Info, History, Files } from '@lucide/vue'
const tabs = [['翻译', Languages], ['历史',History], ['术语表', BookOpen], ['批量',Files], ['设置', Settings], ['关于', Info]] as const
const tab = ref('翻译')

const themes = [
  { id: 'auto', label: '跟随系统', icon: Monitor },
  { id: 'light', label: '浅色', icon: Sun },
  { id: 'dark', label: '深色', icon: Moon },
]
const theme = ref('auto')
const runtime = ref<RuntimeInfo>()
const busy = ref(false)
const error = ref('')
const checkedAt = ref('')

async function refresh() {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    runtime.value = await readRuntime()
    checkedAt.value = new Date().toLocaleTimeString('zh-CN', { hour12: false })
  } catch (reason) {
    runtime.value = undefined
    error.value = reason instanceof Error ? reason.message : '桌面服务连接失败'
  } finally {
    busy.value = false
  }
}

onMounted(refresh)
</script>

<template>
  <div class="shell" :data-theme="theme">
    <main>
      <header>
        <img :src="icon" alt="" width="52" height="52" />
        <div class="brand">
          <h1>IndexTranslate</h1>
          <span>Desktop · 开发预览版 {{ runtime?.version }}</span>
        </div>
        <div class="themes" role="group" aria-label="外观">
          <button v-for="item in themes" :key="item.id" :aria-label="item.label"
            :title="item.label" :aria-pressed="theme === item.id" @click="theme = item.id">
            <component :is="item.icon" :size="17" />
          </button>
        </div>
      </header>

      <nav>
        <button v-for="[name, icon] in tabs" :key="name" :aria-pressed="tab === name" @click="tab=name">
          <component :is="icon" :size="16" />{{ name }}
        </button>
      </nav>
      <Workspace v-show="tab !== '关于'" :tab="tab" @translate="tab='翻译'"/>
      <div v-show="tab === '关于'">
      <h2>运行环境</h2>
      <section aria-label="运行环境">
        <div class="row">
          <span role="status" class="status" :class="{ error }">
            <CircleAlert v-if="error" :size="19" />
            <CircleCheck v-else-if="runtime" :size="19" />
            {{ busy ? '正在连接' : error || 'Rust 核心已连接' }}
          </span>
          <button class="refresh" :disabled="busy" @click="refresh">
            <RefreshCw :size="15" />重新检查
          </button>
        </div>
        <dl>
          <div class="row">
            <dt><Cpu :size="18" />系统架构</dt>
            <dd>{{ runtime ? runtime.os + ' / ' + runtime.arch : '未连接' }}</dd>
          </div>
          <div class="row">
            <dt><Monitor :size="18" />桌面框架</dt>
            <dd>{{ runtime ? 'Tauri ' + runtime.tauriVersion : '未连接' }}</dd>
          </div>
          <div class="row">
            <dt><Layers :size="18" />前端框架</dt>
            <dd>Vue {{ version }}</dd>
          </div>
        </dl>
      </section>
      <footer v-if="runtime">上次检查 {{ checkedAt }}</footer>
      </div>
    </main>
  </div>
</template>
