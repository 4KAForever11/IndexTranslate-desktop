# IndexTranslate Desktop 开发预览版

`rust-rewrite` 分支对应总方案的阶段 0～3。两个 Windows 桌面入口共用 Rust 翻译引擎、SQLite 数据层、批量任务队列和 Axum 代理，默认各用独立数据目录。仓库根目录仍保留 Python 2.x。

| 入口 | 适合验证 | 可执行文件 |
| --- | --- | --- |
| Slint 原生版 | 翻译、历史、基础术语管理、设置、批量文档和图片、本地代理、托盘和热键 | `target/debug/index-native.exe` |
| Tauri 2 + Vue 3 兼容版 | 扩展术语操作、图片校对回填、PDF 文本提取和双语导出、代理配置 | `src-tauri/target/release/index-translate-desktop.exe` |

## 启动原生版

准备 Windows x64、稳定版 Rust MSVC 工具链、Visual Studio C++ 生成工具和 Windows SDK。以下命令在 `rust-exe` 目录运行。

```powershell
cargo run --locked -p index-native
```

在设置中保存语言、主题、模型、首字等待时间、并发数和代理配置。备用端点支持 OpenAI 兼容接口，测试连接会发送固定短句并绕过缓存。Windows 上保存密钥时使用当前用户的 DPAPI，原生版不会自动采用旧版明文密钥。托盘菜单和 Ctrl+Alt+F9 可以恢复窗口。设置页可打开数据目录下的 `native.log`。

### 数据与迁移

- 原生版默认使用 `%LOCALAPPDATA%\IndexTranslateRustPreview`，建目录失败时尝试 EXE 同级的同名目录。测试旧版数据时，先退出旧版并复制整个数据目录，再将环境变量 `INDEX_TRANSLATE_HOME` 设为副本的绝对路径。
- `--legacy-profile` 会直接读写 2.x 数据目录 `%LOCALAPPDATA%\IndexTranslate`。显式指定的 `INDEX_TRANSLATE_HOME` 优先。避免两个程序同时操作同一目录。
- 配置保留未知字段。数据库包括 `translation_cache.db`、`glossary.db`、`history.db`、`jobs.db` 和 `proxy_cache.db`。迁移已有表前生成带版本和时间戳的 `.bak`，使用事务更新，拒绝打开版本过新的库。
- 新任务保存原文快照、分段和翻译选项，不在任务中保存 API 密钥。旧文本任务可以从已有分段续跑。缺少原文快照的旧任务无法可靠还原原始排版，旧图片任务需要重新导入。

## 翻译与批量

- 内置 35B、9B、2B 和 Index-Nailong-9B。普通输入上限 12,000 字符，长文上限 96,000 字符。长文模型只支持文字，实际输出预算受提示词和术语占用影响。
- 流式翻译停止后保留已显示的译文。自动降级仅在首字出现前生效，默认等待 5 秒，设为 0 关闭首字计时。429 会使对应端点的当前模型冷却 30 秒。手动选择备用模型只请求指定服务。
- 文本缓存沿用 2.x 请求键格式，默认保留 7 天、最多 10,000 条。图片、取消和不完整译文不写入缓存。文本最多使用 40 条匹配术语。
- 原生版可多选 TXT、Markdown、SRT、VTT、JSON 和图片。文本支持 UTF-8、UTF-16 和 GBK。按格式回填译文，保留字幕时间轴、JSON 键和 Markdown 代码块。图片按自然顺序分组，可查看缩略图和导出 Markdown 汇总。
- 任务逐段保存，支持暂停、停止、恢复、单段暂停、编辑译文、重试失败和仅重翻占位符告警。原生版可设置单个任务内 1～3 段并发。
- 兼容版支持术语分组和词形扩展、TXT/TSV/CSV 术语导入、图片 JSON/CSV 校对回填，以及 PDF.js 文本提取。双语 PDF 目前使用栅格化页面，导出文字不可选中。原生 PDF、OCR 和语音扩展留在阶段 5。

## 本地代理

原生版默认尝试启动代理，可在设置中关闭自动启动。客户端的 OpenAI Base URL 默认为 `http://127.0.0.1:8080/v1`。如同时运行多个版本，请为各代理选择不同端口。修改配置后重启代理生效。

- `GET /v1/models` 列出模型，`POST /v1/chat/completions` 支持 JSON 和 SSE。
- `GET /v1/health` 和 `GET /v1/stats` 返回服务状态、缓存命中率、排队数和等待 P95。
- 默认最多 4 个并发请求，每秒 3 个请求，独立代理缓存容量 2,000 条。代理只监听回环地址。启用备用端点前请确认允许将客户端输入转发给该服务。

## 启动兼容版

另需 Node.js 22.12+ 或 24、npm 和 WebView2 运行时。

```powershell
npm ci
npm run desktop
```

Vite 监听 `127.0.0.1:1420`。仅运行 `npm run dev` 时网页无法调用桌面命令。兼容版使用独立标识 `com.indextranslate.desktop.preview`，默认数据目录不可写时尝试 EXE 同级的 `IndexTranslatePreviewData`，数据库不可用时提示并退回内存。备用密钥仅本次会话有效。

## 验证和构建

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p index-native -- --smoke-test
```

原生冒烟测试使用 EXE 旁的临时目录，轮流打开五个页面后退出。执行前关闭已有原生实例。将参数改成 `--smoke-test-live` 会向公网 2B 发送固定短句 `Good morning.`，再验证第二次翻译命中缓存。可将 `INDEX_TRANSLATE_SMOKE_IMAGES` 指向已有目录保存截图。

安装前端依赖后，`npm test` 可依次运行文档测试、Rust 工作区测试和 Tauri 测试。`npm run desktop:build` 会检查 TypeScript、构建 Vue 静态资源并嵌入兼容版 EXE，不生成安装包或发布更新。

如果 Windows 的默认临时目录不可写，SQLite 编译或前端构建可能失败。本次验证在当前 PowerShell 会话中指定了项目内的临时目录，然后重新执行测试和构建。

```powershell
$env:TEMP = (New-Item -ItemType Directory -Force -Path ./build).FullName
$env:TMP = $env:TEMP
```

验证旧版迁移时，先关闭旧版，指定包含上述五个数据库的目录。下列可选测试会将数据库和 WAL 复制到临时目录，检查 SQLite 完整性，在副本上执行迁移并重开，核对六张业务表的记录数。默认测试不会读取本机旧库。

```powershell
$env:INDEX_TRANSLATE_TEST_PROFILE = "$env:LOCALAPPDATA\IndexTranslate"
cargo test --workspace --locked migrate_profile_copy -- --ignored
```

## 代码边界与验收

- `apps/desktop` 承载 Slint 窗口、后台命令、文件选择和 Windows 集成。共享工作区使用 Rust 2024。
- `crates/core` 实现请求与流式解析、提示词、缓存、术语、历史、配置迁移、批量调度和代理。代理复用上游请求处理，独立处理 OpenAI 消息、限流和缓存。
- `crates/parsers` 实现原生文档解析与回填。`src` 和 `src-tauri` 保留兼容界面与命令适配器，后者使用独立 Cargo.lock，通过路径依赖引用共享核心。
- 回归覆盖模拟 HTTP、首字降级、流式取消、旧缓存键、事务回滚、旧任务续跑、格式回填和 Windows 原型。发布前仍需在 Windows 10/11 上复核高 DPI、托盘和热键交互，用更多版本的旧库副本验证迁移，补齐多语言提示和原生扩展，并依据 [Slint 授权条款](https://slint.dev/legal/royalty-free/2.0/) 核对发行方式和署名要求。
