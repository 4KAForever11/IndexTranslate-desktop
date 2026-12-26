import { invoke, isTauri } from '@tauri-apps/api/core'
import { computed, ref } from 'vue'

interface Library {
  groups: [string, boolean][]
  terms: [string, string, string][]
  entries: number
  hits: number
  lookups: number
  persistent: boolean
}
export const library = ref<Library>({ groups: [], terms: [], entries: 0, hits: 0, lookups: 0, persistent: true })
export const warning = ref('')
export const enabled = computed(() => library.value.groups.filter(g => g[1]).map(g => g[0]))
export const conflicts = computed(() => {
  const seen = new Set<string>(), duplicates = new Set<string>()
  for (const [group, word, value] of library.value.terms) {
    if (!enabled.value.includes(group) || !value) continue
    const key = word.toLowerCase()
    if (seen.has(key)) duplicates.add(key)
    seen.add(key)
  }
  return duplicates
})
export async function update(edit?: Record<string, unknown>) {
  try {
    if (!isTauri()) throw new Error('浏览器预览，无法连接桌面服务')
    library.value = await invoke<Library>('library', {edit})
    warning.value = library.value.persistent ? '' : '数据目录不可写，术语和缓存仅本次有效'
    return true
  } catch (e) {
    warning.value = String(e)
    return false
  }
}
