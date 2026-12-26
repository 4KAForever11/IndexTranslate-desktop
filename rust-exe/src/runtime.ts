import { invoke, isTauri } from '@tauri-apps/api/core'

export interface RuntimeInfo {
  version: string
  tauriVersion: string
  os: string
  arch: string
}

export function readRuntime(): Promise<RuntimeInfo> {
  if (!isTauri()) {
    throw new Error('浏览器预览，无法连接桌面服务')
  }
  return invoke<RuntimeInfo>('runtime_info')
}
