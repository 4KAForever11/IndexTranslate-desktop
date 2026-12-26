# IndexTranslate Desktop 开发预览版

`rust-rewrite` 分支的第二阶段工程。Windows 窗口用 Tauri 2 承载 Vue 3 和 TypeScript。翻译、术语表和设置页可用。关于页可检查 Rust 连接和运行环境。

预览版使用独立标识 `com.indextranslate.desktop.preview`，与仓库根目录的 Python 2.x 应用共用图标。它不读取旧版配置、密钥或数据库，也不启动代理、扩展或自动更新。

## 翻译与数据

- 内置模型支持 35B、9B、2B 和 Index-Nailong-9B。普通输入上限为 12,000 个字符，长文上限为 96,000 个字符。长文只支持文字，实际输出预算还受提示词和术语占用影响。
- 点击翻译或按 Ctrl+Enter 发起请求，停止会保留已显示的译文。自动降级只在首字出现前生效，默认等待 5 秒，设为 0 可关闭首字计时。429 会使对应端点的当前模型冷却 30 秒。
- 在设置页填写 OpenAI 兼容端点和模型，测试通过后可在翻译页选择备用模型。密钥仅本次会话有效。手动选择后仅请求指定服务。测试发送固定短句并绕过缓存。
- 术语表可分组启用、编辑、搜索、导入 TXT、TSV 或 CSV，并按组导出 TSV。勾选复数或过去式会在保存时生成规则词形。文本只取最长的 40 条命中，图片没有参考文本时会发送选中范围内全部有效术语。
- 缓存和术语分别存放在应用数据目录的 `translation_cache.db` 和 `glossary.db`。默认目录拒绝写入时使用 EXE 同级的 `IndexTranslatePreviewData`。数据库不可用时退回内存并显示提示。缓存沿用 2.x 请求键格式，默认保留 7 天、最多 10,000 条。图片、取消和不完整译文不写入缓存。

## 本地运行

WebView2 默认使用当前用户的应用数据目录。遇到写入权限拒绝时，预览版会在可执行文件旁创建独立临时目录。该目录仅供本次 WebView2 会话使用。

在 Windows x64 上准备 Node.js 22.12+ 或 24、npm、稳定版 Rust MSVC 工具链、Visual Studio C++ 生成工具、Windows SDK 和 WebView2 运行时。从仓库根目录打开 PowerShell。

```powershell
Set-Location rust-exe
npm ci
npm run desktop
```

Tauri 会启动仅监听 `127.0.0.1:1420` 的 Vite 服务。单独执行 `npm run dev` 只预览网页，页面会提示无法连接桌面服务。启动桌面开发模式前请先关闭独立的预览服务。

## 验证和构建

在 `rust-exe` 下执行以下命令。

```powershell
npm test
npm run build
npm run desktop:build
```

- `npm test` 使用 Cargo.lock 执行 Rust 测试，覆盖运行信息、提示词、缓存、术语匹配、长文预算、模拟 HTTP 响应、超时与降级。
- `npm run build` 先执行 Vue 类型检查，再生成静态资源。
- `npm run desktop:build` 自动执行前端构建，并将资源嵌入 `src-tauri/target/release/index-translate-desktop.exe`。该命令不生成安装包或发布更新。

验收时关闭 Vite 并打开 EXE。在关于页确认 Rust 核心已连接。添加术语并翻译含该术语的句子，确认出现命中提示。重复翻译应命中缓存，修改译法后应重新请求。中途停止时检查是否保留已收到的内容。

## 代码边界

- `src/App.vue` 负责界面和交互。通过 `src/runtime.ts` 调用桌面命令。
- `src-tauri/src/main.rs` 负责 Tauri 启动和命令注册。`src-tauri/src/runtime.rs` 负责生成运行信息。
- `src/Workspace.vue` 和 `src/Glossary.vue` 负责翻译和术语交互。`src-tauri/src/engine.rs` 负责网络、重试、取消和流式事件。`prompt.rs` 生成请求体，`store.rs` 管理缓存与术语。
- 代理、批量任务、旧数据及 Python 扩展兼容按后续阶段处理。完成全部迁移和回归后再合并到主分支并发布 3.0。
