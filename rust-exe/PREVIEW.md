# IndexTranslate Rust 1.0.1 · Windows x64

Windows x64。解压后运行 `index-native.exe`。程序使用单独的 `%LOCALAPPDATA%\IndexTranslateRustPreview` 目录，默认不读取旧版账号和数据库（可通过 `--legacy-profile` 或 `INDEX_TRANSLATE_HOME` 指定）。请保留 EXE 文件名，自动更新依赖它。退出时如已开启关闭到托盘，从托盘菜单退出。移除程序前请关闭开机自启，退出后删除解压目录即可，个人数据会保留。

- **翻译与草稿**：支持原文/指令自动保存草稿（500ms 防抖与退出落盘）并在重启后恢复；支持自定义翻译风格、图片文件/截图/剪贴板图片/图片链接翻译，以及直接拖放图片、文档或文件夹到窗口导入。
- **自定义快捷键**：默认 `Ctrl+Alt+F6` 框选、`Ctrl+Alt+F7` 划词、`Ctrl+Alt+F8` 原位替换、`Ctrl+Alt+F9` 唤起窗口，在设置中点击对应的快捷键框，按下新组合键，再点击“应用快捷键”。按 Esc 取消录入。若提示重复或占用，请换一组按键。
- **本地代理高级参数**：支持配置端口、最大并发（1–32）、QPS 限流、代理缓存开关与容量、术语表自动注入、代理降级与备用端点；支持一键复制 `http://127.0.0.1:{port}/v1` 地址。
- **扩展管理**：内置 PDF（lopdf）、Windows OCR、Whisper 离线语音与系统音频实时字幕；支持扫描原生与旧版 2.x 扩展目录、安装本地 ZIP 扩展包（含路径穿越防护与 manifest 校验）、启停/卸载、镜像与环境预检以及批量检查。
- **同步与更新**：WebDAV 双向合并同步（强 ETag 保护、DPAPI 加密密码、本地 `sync.json.bak` 备份与恢复）；关于页从 GitHub 的 rust-rewrite 分支独立检查 Rust 正式版更新，支持重置全部设置。

本包未进行代码签名。建议保留旧版及数据备份，下载后可对照发行页提供的 SHA-256 校验文件。

Made with Slint · https://slint.dev
