# IndexTranslate Desktop 开发预览版

`rust-rewrite` 分支的第一阶段工程。Windows 窗口用 Tauri 2 承载 Vue 3 和 TypeScript。运行环境页从 Rust 查询应用版本、Tauri 版本、操作系统和架构。可以重新检查连接，也可以在本次会话切换浅色、深色和系统主题。

预览版使用独立标识 `com.indextranslate.desktop.preview`，与仓库根目录的 Python 2.x 应用共用图标。它不读取旧版配置、密钥或数据库，也不启动代理、扩展或自动更新。翻译功能从第二阶段开始迁移。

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

- `npm test` 使用 Cargo.lock 执行 Rust 测试，核对命令返回的 JSON 字段及前后端版本。
- `npm run build` 先执行 Vue 类型检查，再生成静态资源。
- `npm run desktop:build` 自动执行前端构建，并将资源嵌入 `src-tauri/target/release/index-translate-desktop.exe`。该命令不生成安装包或发布更新。

验收时关闭 Vite 并打开 EXE。确认页面显示“Rust 核心已连接”和实际系统架构。间隔一秒点击“重新检查”，确认检查时间更新。切换三种主题并缩小窗口，确认文字和操作按钮仍完整可见。

## 代码边界

- `src/App.vue` 负责界面和交互。通过 `src/runtime.ts` 调用桌面命令。
- `src-tauri/src/main.rs` 负责 Tauri 启动和命令注册。`src-tauri/src/runtime.rs` 负责生成运行信息。
- 第二阶段在 Rust 侧接入翻译引擎、流式输出、缓存和术语表。代理、批量任务、旧数据库及 Python 扩展兼容按后续阶段处理。完成全部迁移和回归后再合并到主分支并发布 3.0。
