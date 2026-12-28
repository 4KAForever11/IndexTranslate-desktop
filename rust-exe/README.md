# IndexTranslate Rust 1.2.0

[下载 Slint 原生正式版](https://github.com/4KAForever11/IndexTranslate-desktop/releases/tag/rust-v1.2.0)。Tauri 兼容版仍用于开发验证。两个 Windows 桌面入口共用 Rust 翻译引擎、SQLite 数据层、批量任务队列和 Axum 代理，默认各用独立数据目录。仓库根目录仍保留 Python 2.x。

| 入口 | 适合验证 | 可执行文件 |
| --- | --- | --- |
| Slint 原生版 | 翻译、历史、基础术语管理、设置、批量文档和图片、本地代理、托盘和热键、OCR、PDF、系统字幕 | `target/debug/index-native.exe` |
| Tauri 2 + Vue 3 兼容版 | 扩展术语操作、图片校对回填、PDF 文本提取和双语导出、代理配置 | `src-tauri/target/release/index-translate-desktop.exe` |

## Windows 便携包

运行 `pwsh -File preview.ps1` 构建原生 Windows x64 单文件、绿色 ZIP 和 SHA-256 校验文件。脚本解压 ZIP 后在临时配置中验证八页截图。详见 [使用说明](PREVIEW.md)。手动 Windows CI 只生成构建附件。

Rust 使用独立的 `rust-rewrite/updates/native.json` 和 `rust-v{version}` 标签。发布时上传 `IndexTranslate-native-{version}-win64.exe`，写入真实大小、SHA-256 和 GitHub 发行地址。相同版本重发需同步更新 update.rs 中的 BUILD 和清单 build_id。新进程启动失败时辅助进程尝试恢复旧文件。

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
- 兼容版支持术语分组和词形扩展、TXT/TSV/CSV 术语导入、图片 JSON/CSV 校对回填，以及 PDF.js 文本提取。双语 PDF 目前使用栅格化页面，导出文字不可选中。原生版的 PDF 导出采用文本重排。

## Windows 与扩展

原生版提供以下快捷键。若注册失败，状态栏提示占用。再次打开程序会向当前实例发送显示窗口的事件。在设置中可选开机自启和关闭到托盘。退出托盘程序会停止采集和识别。

| 快捷键 | 原生版行为 |
| --- | --- |
| Ctrl+Alt+F6 | 在虚拟桌面框选，右键或 Esc 取消。通过 Windows OCR 提取文字并调用当前翻译模型。开启悬浮译文时，译文显示在选区位置。 |
| Ctrl+Alt+F7 | 用 UI Automation 读取当前选区并翻译。 |
| Ctrl+Alt+F8 | 翻译后再检查前台窗口和选中文字，以 Unicode 输入替换。密码框、无选区或取词失败时不执行替换。 |
| Ctrl+Alt+F9 | 显示主窗口。 |

原生取词和替换均不改写剪贴板。扩展页的剪贴板按钮仅读取文本。自绘窗口、不支持 TextPattern 的程序及高权限目标可能拒绝取词或替换。截图和语音在本地识别，框选翻译会将识别出的文字发给所选模型。

- PDF 使用 lopdf 逐页取文本，可从扩展页打开，或在批量页分段、续跑及导出译文或双语 PDF。导出使用 A4 重排和 STSong-Light 字体，依赖阅读器的中文字体支持。原图、栏布局和复杂表格不会还原。纯扫描件仍需 OCR。
- OCR 依赖当前用户已安装的 Windows 识别语言。PDF 与 OCR 通过原生程序的独立工作进程运行，使用版本号和请求 ID 检查结果。单次任务最长 90 秒。
- 语音使用 WASAPI 输出设备回环、Rust 分段和 whisper.cpp 1.7.6 独立进程。扩展页可安装约 36 MB 的 x64 包和 tiny 多语言量化模型，来源为 GitHub 和 Hugging Face，模型下载失败时尝试 hf-mirror.com。两项均按固定 SHA-256 校验后安装到数据目录下的 `extensions/whisper-1.7.6`。
- WAV 转写与系统字幕均在本地执行。系统字幕需主动启动，支持至少 16 kHz 的浮点播放设备。只在开启双语选项后将字幕文本发送给翻译模型。采集按静音或最长 6 秒切分，处理落后时可能丢段。停止或关闭到托盘会取消识别。Windows 作业对象用于在宿主退出时清理进程。
- ASR 现阶段选用 Whisper，尚未复现旧版 SenseVoice 的设备选择和延迟表现。需要在实机上继续验证多屏混合 DPI、第三方编辑器、真实音频的延迟和识别质量。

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

Vite 监听 `127.0.0.1:1420`。仅运行 `npm run dev` 时网页无法调用桌面命令。兼容版使用独立标识 `com.indextranslate.desktop.preview`，默认数据目录不可写时尝试 EXE 同级的 `IndexTranslatePreviewData`，数据库不可用时提示并退回内存。备用密钥仅本次会话有效。批量、术语及历史页面首次访问时加载。WebView2 默认目录不可写时，先尝试复用 EXE 同级的 `IndexTranslatePreviewData/WebView`，再尝试临时配置。

## 验证和构建

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p index-native -- --smoke-test
```

原生冒烟测试使用 EXE 旁的临时目录，轮流打开八个页面后退出。执行前关闭已有原生实例。将参数改成 `--smoke-test-live` 会向公网 2B 发送固定短句 `Good morning.`，再验证第二次翻译命中缓存。可将 `INDEX_TRANSLATE_SMOKE_IMAGES` 指向已有目录保存截图。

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

### 可选的扩展测试

构建原生版后，在安装了 PyMuPDF 的测试环境运行 `python tests/native_extensions.py`。该测试用独立阅读器回读导出 PDF，并测试中文路径、错误文件、多页提取和 Windows OCR。测试工具需要 Python，桌面应用不需要。测试前创建 `build` 目录并安装中英文识别语言。

将 `INDEX_TRANSLATE_FIXTURES` 指向含 `whisper-x64.zip`、`ggml-model.bin` 和上游 JFK 语音样本 `test.wav` 的目录，运行 `cargo test --locked -p index-native asr_fixture -- --ignored` 验证安装、转写与取消。

## 代码边界与验收

- `apps/desktop` 承载 Slint 窗口、后台命令、文件选择和 Windows 集成。共享工作区使用 Rust 2024。
- `crates/core` 实现请求与流式解析、提示词、缓存、术语、历史、配置迁移、批量调度和代理。代理复用上游请求处理，独立处理 OpenAI 消息、限流和缓存。
- `crates/parsers` 实现原生文档解析与回填。`src` 和 `src-tauri` 保留兼容界面与命令适配器，后者使用独立 Cargo.lock，通过路径依赖引用共享核心。
- 回归覆盖模拟 HTTP、首字降级、流式取消、旧缓存键、事务回滚、旧任务续跑、格式回填和 Windows 原型。发布前仍需在 Windows 10/11 上复核高 DPI、托盘和热键交互，用更多版本的旧库副本验证迁移，补齐多语言提示和扩展兼容性，并依据 [Slint 授权条款](https://slint.dev/legal/royalty-free/2.0/) 核对发行方式和署名要求。
