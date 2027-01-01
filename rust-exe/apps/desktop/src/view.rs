slint::slint! {
    #[edition="1.19"]
    import { Button, LineEdit, TextEdit, ComboBox, SpinBox, CheckBox, ListView, ScrollView, Palette } from "std-widgets.slint";

    global Theme {
        in-out property <bool> dark;
        out property <color> window-bg: dark ? #202023 : #f3f4f6;
        out property <color> rail-bg: dark ? #1c1c1f : #eceff4;
        out property <color> card-bg: dark ? #2b2b2e : #ffffff;
        out property <color> card-alt: dark ? #313135 : #fafafa;
        out property <color> border: dark ? #3c3c41 : #e4e6eb;
        out property <color> border-strong: dark ? #4a4a50 : #d3d6dc;
        out property <color> text: dark ? #f2f2f5 : #1b1b1f;
        out property <color> muted: dark ? #a4a6ad : #71737a;
        out property <color> accent: dark ? #4ca0e8 : #0078d4;
        out property <color> accent-solid: #0078d4;
        out property <color> accent-soft: dark ? #1e3a52 : #e5f1fb;
        out property <color> hover: dark ? #ffffff14 : #0000000c;
        out property <color> active-nav: dark ? #34363c : #dfe7f0;
        out property <color> ok: dark ? #54b054 : #107c10;
        out property <color> warn: dark ? #e0a030 : #b26a00;
        out property <color> danger: dark ? #f1707b : #c42b1c;
    }

    component VecIcon inherits Rectangle {
        in property <string> cmds;
        in property <color> tint: Theme.text;
        in property <length> icon-size: 16px;
        width: icon-size;
        height: icon-size;
        Path {
            width: 100%;
            height: 100%;
            viewbox-x: 0;
            viewbox-y: 0;
            viewbox-width: 24;
            viewbox-height: 24;
            stroke: root.tint;
            stroke-width: 1.8px;
            fill: transparent;
            commands: root.cmds;
        }
    }

    component IconBtn inherits Rectangle {
        in property <string> cmds;
        in property <bool> enabled: true;
        in property <bool> active: false;
        in property <color> active-color: Theme.accent;
        callback clicked();
        width: 30px;
        height: 30px;
        border-radius: 6px;
        border-width: active ? 1px : 0px;
        border-color: active ? active-color : transparent;
        background: !enabled ? transparent : active ? Theme.accent-soft : ta.has-hover ? Theme.hover : transparent;
        animate background { duration: 105ms; }
        VecIcon {
            x: 7px; y: 7px;
            cmds: root.cmds;
            icon-size: 16px;
            tint: !root.enabled ? Theme.muted : root.active ? root.active-color : Theme.text;
        }
        ta := TouchArea {
            enabled: root.enabled;
            mouse-cursor: root.enabled ? pointer : default;
            clicked => { root.clicked(); }
        }
    }

    component Chip inherits Rectangle {
        in property <string> label;
        in property <bool> active: false;
        in property <bool> enabled: true;
        in property <string> icon-cmds: "";
        callback clicked();
        horizontal-stretch: 0;
        height: 30px;
        border-radius: 6px;
        border-width: 1px;
        border-color: active ? Theme.accent-solid : Theme.border-strong;
        background: active ? Theme.accent-solid : ta.has-hover ? Theme.hover : Theme.card-bg;
        animate background, border-color { duration: 115ms; }
        HorizontalLayout {
            padding-left: 12px;
            padding-right: 12px;
            spacing: 6px;
            alignment: center;
            if root.icon-cmds != "" : Rectangle {
                width: 14px;
                VecIcon {
                    y: 8px;
                    cmds: root.icon-cmds;
                    icon-size: 14px;
                    tint: root.active ? #ffffff : Theme.text;
                }
            }
            Text {
                text: root.label;
                font-size: 12px;
                font-weight: root.active ? 600 : 400;
                color: root.active ? #ffffff : !root.enabled ? Theme.muted : Theme.text;
                vertical-alignment: center;
            }
        }
        ta := TouchArea {
            enabled: root.enabled;
            mouse-cursor: root.enabled ? pointer : default;
            clicked => { root.clicked(); }
        }
    }

    component HotkeyField inherits Rectangle {
        in property <bool> enabled: true;
        in property <int> slot;
        in property <string> value;
        in property <bool> english;
        in-out property <int> recording;
        callback capture(string, string);
        private property <bool> listening: recording == slot && enabled;
        changed listening => { if self.listening { keys.focus(); } }
        width: 170px; height: 34px;
        border-radius: 5px;
        border-width: 1px;
        border-color: listening ? Theme.accent : Theme.border-strong;
        background: listening ? Theme.accent-soft : hover.has-hover && enabled ? Theme.hover : Theme.card-bg;
        animate background, border-color { duration: 110ms; }
        Text {
            text: root.listening ? (root.english ? "Press shortcut..." : "请按组合键…") : root.value;
            horizontal-alignment: center; vertical-alignment: center;
            font-size: 12px;
            color: !root.enabled ? Theme.muted : root.listening ? Theme.accent : Theme.text;
            overflow: elide;
        }
        keys := FocusScope {
            enabled: root.enabled;
            changed has-focus => {
                if !self.has-focus && root.recording == root.slot { root.recording = 0; }
            }
            key-pressed(e) => {
                if !root.listening {
                    if e.text == Key.Return || e.text == " " { root.recording = root.slot; return accept; }
                    return reject;
                }
                if e.text == Key.Escape { root.recording = 0; return accept; }
                root.capture(e.text, (e.modifiers.control ? "Ctrl+" : "") + (e.modifiers.alt ? "Alt+" : "") +
                    (e.modifiers.shift ? "Shift+" : "") + (e.modifiers.meta ? "Win+" : ""));
                return accept;
            }
        }
        hover := TouchArea {
            enabled: root.enabled;
            mouse-cursor: pointer;
            clicked => { keys.focus(); root.recording = root.slot; }
        }
    }

    component FluentSwitch inherits Rectangle {
        in-out property <bool> checked;
        in property <string> label: "";
        in property <bool> enabled: true;
        callback toggled();
        height: 24px;
        HorizontalLayout {
            spacing: 8px;
            alignment: start;
            Rectangle {
                width: 40px;
                height: 20px;
                y: 2px;
                border-radius: 10px;
                border-width: root.checked ? 0px : 1px;
                border-color: Theme.border-strong;
                background: !root.enabled ? Theme.border : root.checked ? Theme.accent-solid : Theme.card-alt;
                animate background { duration: 130ms; }
                Rectangle {
                    x: root.checked ? 22px : 3px;
                    y: 3px;
                    width: 14px;
                    height: 14px;
                    border-radius: 7px;
                    background: root.checked ? #ffffff : Theme.muted;
                    animate x, background { duration: 145ms; easing: ease-out; }
                }
            }
            if root.label != "" : Text {
                text: root.label;
                font-size: 13px;
                color: root.enabled ? Theme.text : Theme.muted;
                vertical-alignment: center;
            }
        }
        TouchArea {
            enabled: root.enabled;
            mouse-cursor: root.enabled ? pointer : default;
            clicked => {
                root.checked = !root.checked;
                root.toggled();
            }
        }
    }

    component NavItem inherits Rectangle {
        in property <string> label;
        in property <string> icon-cmds;
        in property <bool> active;
        callback clicked();
        height: 36px;
        border-radius: 6px;
        background: active ? Theme.active-nav : ta.has-hover ? Theme.hover : transparent;
        animate background { duration: 140ms; easing: ease-out; }
        Rectangle {
            x: 2px; y: (parent.height - self.height) / 2;
            width: 3px; height: root.active ? 18px : 0px;
            animate height { duration: 160ms; easing: ease-out; }
            border-radius: 1.5px;
            background: Theme.accent-solid;
        }
        HorizontalLayout {
            padding-left: 14px;
            padding-right: 10px;
            spacing: 10px;
            alignment: start;
            Rectangle {
                width: 16px;
                VecIcon {
                    y: 10px;
                    cmds: root.icon-cmds;
                    icon-size: 16px;
                    tint: root.active ? Theme.accent : Theme.text;
                }
            }
            Text {
                text: root.label;
                font-size: 13px;
                font-weight: root.active ? 600 : 400;
                color: Theme.text;
                vertical-alignment: center;
            }
        }
        ta := TouchArea {
            mouse-cursor: pointer;
            clicked => { root.clicked(); }
        }
    }

    component Card inherits Rectangle {
        border-radius: 10px;
        border-width: 1px;
        border-color: Theme.border;
        background: Theme.card-bg;
    }

    component Divider inherits Rectangle {
        height: 1px;
        background: Theme.border;
    }

    component SettingRow inherits Rectangle {
        in property <string> title;
        in property <string> subtitle: "";
        HorizontalLayout {
            spacing: 16px;
            padding-top: 6px;
            padding-bottom: 6px;
            VerticalLayout {
                horizontal-stretch: 1;
                alignment: center;
                spacing: 2px;
                Text { text: root.title; font-size: 13px; font-weight: 600; color: Theme.text; }
                if root.subtitle != "" : Text { text: root.subtitle; font-size: 11px; color: Theme.muted; wrap: word-wrap; }
            }
            HorizontalLayout {
                alignment: end;
                spacing: 8px;
                @children
            }
        }
    }

    component StatusDot inherits Rectangle {
        in property <int> kind: 0;
        width: 8px;
        height: 8px;
        border-radius: 4px;
        background: kind == 1 ? Theme.ok : kind == 2 ? Theme.warn : kind == 3 ? Theme.danger : Theme.accent;
    }

    export component Tray inherits SystemTrayIcon {
        icon: @image-url("../../../../assets/icon.png");
        tooltip: "IndexTranslate";
        callback restore();
        callback selection();
        callback snip();
        callback toggle-proxy();
        callback exit-app();
        Menu {
            MenuItem { title: "打开主窗口 / Show"; activated => { root.restore(); } }
            MenuItem { title: "划词翻译 / Selection"; activated => { root.selection(); } }
            MenuItem { title: "框选截图 / Snip OCR"; activated => { root.snip(); } }
            MenuItem { title: "启停本地代理 / Proxy"; activated => { root.toggle-proxy(); } }
            MenuItem { title: "退出 / Exit"; activated => { root.exit-app(); } }
        }
    }

    export component FloatView inherits Window {
        title: "IndexTranslate";
        always-on-top: root.pinned;
        preferred-width: 440px; preferred-height: 210px;
        in-out property <bool> dark;
        in-out property <bool> pinned: true;
        in property <string> result;
        in property <string> status;
        callback copy-result();
        callback open-main();
        background: dark ? #202023 : #f3f4f6;
        VerticalLayout {
            padding: 10px;
            spacing: 8px;
            HorizontalLayout {
                spacing: 6px;
                Text { text: "IndexTranslate"; font-size: 13px; font-weight: 700; color: root.dark ? #f2f2f5 : #1b1b1f; vertical-alignment: center; }
                Text { text: root.status; font-size: 11px; color: root.dark ? #a4a6ad : #71737a; vertical-alignment: center; overflow: elide; }
                Rectangle { horizontal-stretch: 1; }
                Button { text: root.pinned ? "已置顶" : "置顶"; clicked => { root.pinned = !root.pinned; } }
                Button { text: "复制"; enabled: root.result != ""; clicked => { root.copy-result(); } }
                Button { text: "主窗口"; primary: true; clicked => { root.open-main(); } }
            }
            TextEdit { read-only: true; wrap: word-wrap; text: root.result; vertical-stretch: 1; }
        }
    }

    export struct PatchBox { left: float, top: float, wide: float, high: float, label: string }
    export struct HistoryItem { source: string, result: string, meta: string, thumb: image }
    export component Desktop inherits Window {
        title: "IndexTranslate · Rust";
        icon: @image-url("../../../../assets/icon.png");
        min-width: 1020px; min-height: 580px;
        preferred-width: 1180px; preferred-height: 760px;

        // Language & styles
        in-out property <bool> english;
        in-out property <[string]> style-names;
        in-out property <[string]> style-ids;
        in-out property <[string]> style-prompts;
        in-out property <int> style-index;
        out property <string> style-id: root.style-ids[root.style-index];
        out property <string> style-prompt: root.style-prompts[root.style-index];
        in-out property <bool> show-style-editor;
        in-out property <string> edit-style-name;
        in-out property <string> edit-style-prompt;
        in-out property <bool> show-url-bar;
        in-out property <string> image-url;

        // Core translate & batch state
        in-out property <string> segment;
        in-out property <bool> comparison;
        in-out property <bool> pdf-mode;
        in-out property <bool> monitoring;
        in-out property <bool> record-source;
        in-out property <bool> plural;
        in-out property <bool> past;
        in-out property <string> inflection-preview;
        in-out property <[string]> glossary-groups;
        in-out property <int> glossary-group-index;
        in-out property <int> batch-filter;
        in-out property <bool> preserve-layout;
        in-out property <bool> streaming;
        in-out property <bool> glossary-on;
        in-out property <image> picture;
        in-out property <bool> attached;

        // Updates & WebDAV
        in-out property <bool> checking;
        in-out property <bool> auto-update;
        in-out property <bool> available;
        in-out property <bool> syncing;
        in-out property <int> pending;
        in-out property <string> dav;
        in-out property <string> user;
        in-out property <string> password;
        in-out property <string> report;
        in-out property <string> update-info;
        in-out property <string> version;
        in-out property <string> data-dir;
        callback maintain(string);

        // System, hotkeys & audio
        in-out property <bool> startup;
        in-out property <bool> recording;
        in-out property <bool> bilingual;
        in-out property <string> caption;
        in-out property <bool> tray-hide;
        in-out property <bool> quick;
        in-out property <int> patch-x;
        in-out property <int> patch-y;
        in-out property <int> patch-w;
        in-out property <int> patch-h;
        in-out property <bool> floating;
        in-out property <string> shot-hotkey: "Ctrl+Alt+F6";
        in-out property <string> popup-hotkey: "Ctrl+Alt+F7";
        in-out property <bool> popup-enabled: true;
        in-out property <string> replace-hotkey: "Ctrl+Alt+F8";
        in-out property <bool> replace-enabled: true;
        in-out property <string> show-hotkey: "Ctrl+Alt+F9";
        in-out property <string> hotkey-status;
        in-out property <int> hotkey-slot;
        callback capture-key(string, string);
        private property <bool> entering;
        Timer { running: root.entering; interval: 16ms; triggered => { root.entering = false; } }

        // Extensions manager
        in-out property <[string]> ext-rows;
        in-out property <int> ext-selected: -1;
        in-out property <[string]> remote-rows;
        in-out property <int> remote-index: -1;
        in-out property <string> preflight-report;

        // Appearance, translation & proxy settings
        in-out property <bool> dark;
        in-out property <int> page;
        in-out property <int> model;
        in-out property <int> src;
        in-out property <int> dst;
        in property <[string]> languages;
        in-out property <string> original;
        in-out property <string> translated;
        in-out property <string> instruction;
        in-out property <string> api-base;
        in-out property <int> timeout-sec: 120;
        in-out property <int> cache-ttl: 7;
        in-out property <int> keep-history: 500;
        in-out property <string> temperature: "0.0";
        in-out property <int> capture-target: 0;
        in-out property <string> endpoint;
        in-out property <string> custom;
        in-out property <string> secret;
        in-out property <int> port: 8080;
        in-out property <int> delay: 5;
        in-out property <int> parallel: 1;
        in-out property <int> rate-concurrency: 3;
        in-out property <string> rate-interval: "0.25";
        in-out property <bool> cache: true;
        in-out property <bool> fallback: true;
        in-out property <bool> auto-start: true;
        in-out property <bool> use-backup;
        in-out property <int> proxy-concurrency: 4;
        in-out property <string> proxy-qps: "3.0";
        in-out property <bool> proxy-cache: true;
        in-out property <int> proxy-cache-size: 2000;
        in-out property <bool> proxy-glossary: true;
        in-out property <bool> proxy-fallback: true;

        // Runtime & list state
        in-out property <bool> dual: true;
        in-out property <bool> busy;
        in-out property <int> busy-page: -1;
        in-out property <int> list-generation: 0;
        in-out property <bool> online;
        in-out property <string> stats;
        in-out property <string> status: "就绪";
        in-out property <int> status-kind: 0;
        in-out property <string> elapsed;
        in-out property <string> keyword;
        in-out property <int> history-page;
        in property <int> history-count;
        in-out property <[HistoryItem]> history-items;
        in-out property <bool> history-detail;
        callback search-history(bool);
        in-out property <string> term;
        in-out property <string> meaning;
        in-out property <string> group-name: "默认";
        in-out property <string> job-id;
        in-out property <bool> batch-running;
        in-out property <string> batch-control;
        in-out property <bool> can-remove-segments;
        in-out property <[bool]> marks;
        in-out property <int> marked-count;
        in-out property <int> mark-anchor: -1;
        callback mark-unit(int, bool);
        public function reset-marks() {
            root.marks = [];
            root.marked-count = 0;
            root.mark-anchor = -1;
        }
        in-out property <string> job-title;
        in-out property <string> review;
        in property <image> preview;
        in-out property <int> selected: -1;
        in-out property <[string]> rows;
        in property <[string]> jobs;
        in-out property <bool> pin;

        callback action(string);
        callback has-image() -> bool;
        in-out property <image> overlay;
        in-out property <[PatchBox]> patches;
        in-out property <bool> show-patches: true;
        callback choose(int);
        callback select-job(int);
        callback find-unit(int) -> int;
        callback draft-dirty();
        callback term-changed();

        changed dark => {
            Theme.dark = self.dark;
            Palette.color-scheme = self.dark ? ColorScheme.dark : ColorScheme.light;
        }
        pure function tr(a: string, b: string) -> string { return root.english ? b : a; }
        always-on-top: root.pin;
        background: Theme.window-bg;

        public function navigate(i: int) {
            root.hotkey-slot = 0;
            root.entering = true;
            root.pdf-mode = i == 7;
            root.page = i == 7 ? 3 : i;
            root.comparison = i == 7;
            root.job-id = "";
            root.can-remove-segments = false;
            root.reset-marks();
            root.rows = []; root.review = ""; root.segment = "";
            root.history-items = []; root.history-detail = false;
            root.selected = -1; root.keyword = ""; root.history-page = 0;
            root.batch-filter = 0;
            root.action("refresh");
        }

        // Global window shortcut: Ctrl+Shift+D toggles Dark/Light mode
        FocusScope {
            key-pressed(e) => {
                if (e.text == "d" || e.text == "D") && e.modifiers.control && e.modifiers.shift {
                    root.dark = !root.dark;
                    return accept;
                }
                return reject;
            }
            HorizontalLayout {
                // ===================== LEFT NAVIGATION RAIL =====================
                Rectangle {
                    width: 176px;
                    background: Theme.rail-bg;
                    HorizontalLayout {
                        VerticalLayout {
                            padding: 10px;
                            spacing: 4px;
                            // Crisp vector brand badge matching original blue rounded-square "译"
                            HorizontalLayout {
                                height: 46px;
                                spacing: 10px;
                                padding-left: 4px;
                                Rectangle {
                                    width: 28px;
                                    height: 28px;
                                    y: 9px;
                                    border-radius: 7px;
                                    background: #0078d4;
                                    Text {
                                        text: "译";
                                        color: #ffffff;
                                        font-size: 15px;
                                        font-weight: 700;
                                        horizontal-alignment: center;
                                        vertical-alignment: center;
                                    }
                                }
                                VerticalLayout {
                                    alignment: center;
                                    spacing: 0px;
                                    Text { text: "IndexTranslate"; font-size: 14px; font-weight: 700; color: Theme.text; }
                                    Text { text: "Rust Native"; font-size: 10px; color: Theme.muted; }
                                }
                            }
                            NavItem {
                                label: root.tr("翻译", "Translate");
                                icon-cmds: "M4 5h10 M9 3v2 M5 5c0 4 2 8 6 10 M13 5c-1 4-4 8-8 10 M13 19l4-10 4 10 M14.5 16h5";
                                active: !root.pdf-mode && root.page == 0;
                                clicked => { root.navigate(0); }
                            }
                            NavItem {
                                label: root.tr("历史", "History");
                                icon-cmds: "M12 3a9 9 0 1 1 -6.36 2.64 M3 5v4h4 M12 7v5l3.5 2";
                                active: !root.pdf-mode && root.page == 1;
                                clicked => { root.navigate(1); }
                            }
                            NavItem {
                                label: root.tr("术语表", "Glossary");
                                icon-cmds: "M4 5.5A2.5 2.5 0 0 1 6.5 3H20v17H6.5A2.5 2.5 0 0 0 4 22V5.5z M4 19.5A2.5 2.5 0 0 1 6.5 17H20 M9 8h7 M9 12h5";
                                active: !root.pdf-mode && root.page == 2;
                                clicked => { root.navigate(2); }
                            }
                            NavItem {
                                label: root.tr("批量", "Batch");
                                icon-cmds: "M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z";
                                active: !root.pdf-mode && root.page == 3;
                                clicked => { root.navigate(3); }
                            }
                            NavItem {
                                label: root.tr("PDF 长文", "PDF");
                                icon-cmds: "M6 2h8l5 5v15H6V2z M14 2v5h5 M9 12h6 M9 16h6";
                                active: root.pdf-mode;
                                clicked => { root.navigate(7); }
                            }
                            NavItem {
                                label: root.tr("扩展", "Extensions");
                                icon-cmds: "M4 4h7v7H4z M13 4h7v7h-7z M4 13h7v7H4z M16.5 13v7 M13 16.5h7";
                                active: !root.pdf-mode && root.page == 5;
                                clicked => { root.navigate(5); }
                            }
                            Rectangle { vertical-stretch: 1; }
                            Divider {}
                            NavItem {
                                label: root.tr("设置", "Settings");
                                icon-cmds: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z M19.4 15l1.6 1-2 3.4-1.8-.6a7.3 7.3 0 0 1-1.9 1.1L15 22h-4l-.3-2.1a7.3 7.3 0 0 1-1.9-1.1l-1.8.6-2-3.4 1.6-1a7.5 7.5 0 0 1 0-2.2L5 11.8l2-3.4 1.8.6a7.3 7.3 0 0 1 1.9-1.1L11 5.8h4l.3 2.1a7.3 7.3 0 0 1 1.9 1.1l1.8-.6 2 3.4-1.6 1a7.5 7.5 0 0 1 0 2.2z";
                                active: root.page == 4;
                                clicked => { root.navigate(4); }
                            }
                            NavItem {
                                label: root.tr("关于与同步", "About & Sync");
                                icon-cmds: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z M12 16v-4 M12 8h.01";
                                active: root.page == 6;
                                clicked => { root.navigate(6); }
                            }
                            NavItem {
                                label: root.dark ? root.tr("浅色模式", "Light mode") : root.tr("深色模式", "Dark mode");
                                icon-cmds: root.dark
                                    ? "M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10z M12 1v3 M12 20v3 M4.2 4.2l2.1 2.1 M17.7 17.7l2.1 2.1 M1 12h3 M20 12h3 M4.2 19.8l2.1-2.1 M17.7 6.3l2.1-2.1"
                                    : "M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z";
                                active: false;
                                clicked => { root.dark = !root.dark; }
                            }
                        }
                        Rectangle { width: 1px; background: Theme.border; }
                    }
                }

                // ===================== MAIN CONTENT AREA =====================
                VerticalLayout {
                    padding: 18px;
                    opacity: 0.65;
                    states [
                        showing when !root.entering : {
                            opacity: 1;
                            in { animate opacity { duration: 160ms; easing: ease-out; } }
                        }
                    ]
                    spacing: 12px;

                    // ===================== PAGE 6: ABOUT & SYNC =====================
                    if root.page == 6 : ScrollView {
                        vertical-stretch: 1;
                        horizontal-scrollbar-policy: always-off;
                        content-width: self.visible-width;
                        VerticalLayout {
                            width: parent.visible-width;
                            spacing: 12px; padding-right: 12px;
                            Text { text: root.tr("关于与云同步", "About & Sync"); font-size: 20px; font-weight: 700; color: Theme.text; }
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 12px;
                                    HorizontalLayout {
                                        spacing: 12px;
                                        Rectangle {
                                            width: 40px; height: 40px; border-radius: 10px; background: #0078d4;
                                            Text { text: "译"; color: #ffffff; font-size: 20px; font-weight: 700; horizontal-alignment: center; vertical-alignment: center; }
                                        }
                                        VerticalLayout {
                                            alignment: center; spacing: 2px;
                                            Text { text: "IndexTranslate Desktop  " + root.version; font-size: 16px; font-weight: 700; color: Theme.text; }
                                            Text { text: root.tr("全 Rust 原生桌面客户端 · #MadeWithSlint", "Native Rust Desktop Client · #MadeWithSlint"); font-size: 12px; color: Theme.muted; }
                                        }
                                        Rectangle { horizontal-stretch: 1; }
                                        Button { text: root.tr("重置全部设置", "Reset settings"); enabled: !root.busy && !root.syncing; clicked => { root.maintain("reset-settings"); } }
                                    }
                                    HorizontalLayout {
                                        spacing: 8px;
                                        Button { text: root.tr("官方 GitHub 仓库", "GitHub Repo"); primary: true; clicked => { root.action("project"); } }
                                        Button { text: root.tr("下载与发行版", "Releases"); clicked => { root.action("releases"); } }
                                        Button { text: root.tr("服务主页", "Service Home"); clicked => { root.action("service-home"); } }
                                        Rectangle { horizontal-stretch: 1; }
                                    }
                                    HorizontalLayout {
                                        spacing: 8px;
                                        Text { text: root.tr("数据目录：", "Data dir: ") + root.data-dir; font-size: 11px; color: Theme.muted; overflow: elide; vertical-alignment: center; }
                                        Rectangle { horizontal-stretch: 1; }
                                        Button { text: root.tr("打开数据目录", "Open folder"); clicked => { root.action("data-dir"); } }
                                    }
                                }
                            }
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 10px;
                                    Text { text: root.tr("WebDAV 跨设备同步", "WebDAV Sync"); font-size: 15px; font-weight: 600; color: Theme.text; }
                                    Text { text: root.tr("同步术语表、风格预设与偏好设置（应用密码经 Windows DPAPI 本地加密）", "Syncs glossaries, styles and preferences (password protected via DPAPI)"); font-size: 11px; color: Theme.muted; }
                                    LineEdit { text <=> root.dav; placeholder-text: root.tr("已有目录地址 https://…", "Existing directory https://…"); }
                                    HorizontalLayout {
                                        spacing: 8px;
                                        LineEdit { text <=> root.user; placeholder-text: root.tr("用户名", "Username"); }
                                        LineEdit { text <=> root.password; input-type: InputType.password; placeholder-text: root.tr("应用密码", "App password"); }
                                        Button { text: root.tr("保存连接", "Save"); enabled: !root.syncing; clicked => { root.maintain("save-dav"); } }
                                    }
                                    HorizontalLayout {
                                        spacing: 8px;
                                        Button { text: root.tr("预览同步", "Preview sync"); enabled: !root.syncing && root.dav != ""; clicked => { root.maintain("preview"); } }
                                        Button { text: root.tr("恢复预览", "Preview backup"); enabled: !root.syncing; clicked => { root.maintain("recover-preview"); } }
                                        if root.pending != 0 : Button { primary: true; text: root.pending == 1 ? root.tr("确认同步", "Sync now") : root.tr("确认恢复", "Restore"); enabled: !root.syncing && !root.busy; clicked => { root.maintain(root.pending == 1 ? "sync" : "recover"); } }
                                        Rectangle { horizontal-stretch: 1; }
                                    }
                                    TextEdit { read-only: true; wrap: word-wrap; text: root.report; min-height: 105px; }
                                }
                            }
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 10px;
                                    Text { text: root.tr("软件更新", "Software Updates"); font-size: 15px; font-weight: 600; color: Theme.text; }
                                    HorizontalLayout {
                                        spacing: 12px;
                                        FluentSwitch { label: root.tr("启动后自动检查", "Check on startup"); checked <=> root.auto-update; toggled => { root.maintain("auto"); } }
                                        Text { text: "GitHub · Rust"; font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                        Button { text: root.tr("检查更新", "Check updates"); enabled: !root.checking; clicked => { root.maintain("check"); } }
                                        if root.available : Button { primary: true; text: root.tr("下载并重启", "Install & restart"); enabled: !root.checking && !root.busy && !root.syncing && !root.recording; clicked => { root.maintain("upgrade"); } }
                                        Rectangle { horizontal-stretch: 1; }
                                    }
                                    Text { text: root.update-info; wrap: word-wrap; color: Theme.muted; font-size: 12px; }
                                }
                            }
                        }
                    }

                    // ===================== PAGE 5: EXTENSIONS =====================
                    if root.page == 5 : ScrollView {
                        vertical-stretch: 1;
                        horizontal-scrollbar-policy: always-off;
                        content-width: self.visible-width;
                        VerticalLayout {
                            width: parent.visible-width;
                            spacing: 12px; padding-right: 12px;
                            HorizontalLayout {
                                spacing: 10px;
                                Text { text: root.tr("扩展中心", "Extensions"); font-size: 20px; font-weight: 700; color: Theme.text; vertical-alignment: center; }
                                Rectangle { horizontal-stretch: 1; }
                                Button { text: root.tr("镜像与环境预检", "Preflight check"); enabled: !root.busy; clicked => { root.action("ext-preflight"); } }
                                Button { text: root.tr("+ 安装本地 ZIP", "+ Install ZIP"); primary: true; enabled: !root.busy; clicked => { root.action("ext-install-zip"); } }
                                Button { text: root.tr("扩展目录", "Folder"); clicked => { root.action("folder"); } }
                            }
                            Text {
                                text: root.tr("PDF 解析、本地 OCR 截屏与 Whisper 语音识别均在独立子进程中隔离运行，崩溃不影响主程序。", "PDF, Windows OCR and Whisper ASR run in isolated child processes.");
                                font-size: 12px; color: Theme.muted;
                            }
                            HorizontalLayout {
                                spacing: 8px;
                                Button { text: root.tr("获取官方目录", "Load catalog"); enabled: !root.busy; clicked => {root.action("catalog");} }
                                ComboBox { model: root.remote-rows; current-index <=> root.remote-index; enabled: !root.busy; }
                                Button { text: root.tr("安装 / 更新", "Install / Update"); enabled: !root.busy && root.remote-index >= 0; clicked => {root.action("catalog-install");} }
                            }
                            Card {
                                VerticalLayout {
                                    padding: 16px; spacing: 10px;
                                    Text { text: root.tr("内置快捷工具 (OCR / PDF / 划词)", "Built-in Tools (OCR / PDF / Selection)"); font-weight: 600; color: Theme.text; }
                                    HorizontalLayout {
                                        spacing: 12px;
                                        FluentSwitch { checked <=> root.floating; label: root.tr("悬浮译文窗", "Floating result"); }
                                        Button { text: root.tr("剪贴板翻译", "Clipboard"); enabled: !root.busy; clicked => { root.action("clipboard"); } }
                                        Text { text: root.tr("划词 ", "Sel ") + root.popup-hotkey + "  ·  " + root.tr("替换 ", "Replace ") + root.replace-hotkey; font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                        Rectangle { horizontal-stretch: 1; }
                                    }
                                    HorizontalLayout {
                                        spacing: 8px;
                                        Text { text: "PDF · lopdf"; font-size: 12px; color: Theme.muted; vertical-alignment: center; width: 96px; }
                                        Button { text: root.tr("打开 PDF", "Open PDF"); enabled: !root.busy; clicked => { root.action("pdf"); } }
                                        Text { text: "OCR · Windows"; font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                        Button { text: root.tr("框选翻译", "Snip") + " " + root.shot-hotkey; enabled: !root.busy; clicked => { root.action("select"); } }
                                        Button { text: root.tr("识别图片", "OCR image"); enabled: !root.busy; clicked => { root.action("ocr"); } }
                                        Rectangle { horizontal-stretch: 1; }
                                    }
                                }
                            }
                            Card {
                                VerticalLayout {
                                    padding: 16px; spacing: 10px;
                                    Text { text: root.tr("实时字幕与语音识别 (Whisper 1.7.6)", "Live Captions & ASR (Whisper 1.7.6)"); font-weight: 600; color: Theme.text; }
                                    HorizontalLayout {
                                        spacing: 10px;
                                        Button { text: root.tr("安装 / 校验 Whisper (36 MB)", "Install Whisper (36 MB)"); enabled: !root.busy; clicked => { root.action("install"); } }
                                        Button { text: root.tr("转写 WAV", "Transcribe WAV"); enabled: !root.busy; clicked => { root.action("asr"); } }
                                        Button { primary: root.recording; text: root.recording ? root.tr("停止系统字幕", "Stop captions") : root.tr("系统音频字幕", "System captions"); clicked => { root.action("captions"); } }
                                        FluentSwitch { checked <=> root.bilingual; enabled: !root.recording; label: root.tr("实时翻译字幕", "Translate captions"); }
                                        Rectangle { horizontal-stretch: 1; }
                                    }
                                    TextEdit { text: root.caption; read-only: true; wrap: word-wrap; min-height: 72px; }
                                }
                            }
                            Card {
                                VerticalLayout {
                                    padding: 16px; spacing: 10px;
                                    HorizontalLayout {
                                        spacing: 8px;
                                        Text { text: root.tr("已安装与旧版 2.x 扩展", "Installed & Legacy Extensions"); font-weight: 600; color: Theme.text; vertical-alignment: center; }
                                        Rectangle { horizontal-stretch: 1; }
                                        Button { text: root.tr("使用", "Run"); primary: true; enabled: root.ext-selected >= 0 && !root.busy; clicked => { root.action("ext-run"); } }
                                        Button { text: root.tr("批量检查/更新", "Check all"); enabled: !root.busy; clicked => { root.action("ext-update-all"); } }
                                        Button { text: root.tr("启用 / 停用", "Toggle"); enabled: root.ext-selected >= 0 && !root.busy; clicked => { root.action("ext-toggle"); } }
                                        Button { text: root.tr("卸载", "Uninstall"); enabled: root.ext-selected >= 0 && !root.busy; clicked => { root.action("ext-uninstall"); } }
                                        Button { text: root.tr("刷新", "Refresh"); clicked => { root.action("refresh"); } }
                                    }
                                    ListView {
                                        min-height: 120px;
                                        for item[i] in root.ext-rows : Rectangle {
                                            height: 44px;
                                            border-radius: 6px;
                                            background: root.ext-selected == i ? Theme.accent-soft : Theme.card-alt;
                                            Text { x: 12px; width: parent.width - 24px; text: item; color: Theme.text; font-size: 12px; overflow: elide; vertical-alignment: center; }
                                            TouchArea { clicked => { root.ext-selected = i; } }
                                        }
                                    }
                                    if root.overlay.width > 0 : Button {
                                        text: root.show-patches ? "查看原图" : "查看译文";
                                        clicked => { root.show-patches = !root.show-patches; }
                                    }
                                    if root.overlay.width > 0 : Rectangle {
                                        height: self.width * root.overlay.height / max(1, root.overlay.width);
                                        Image { source: root.overlay; width: 100%; height: 100%; }
                                        for p in root.patches : Rectangle {
                                            visible: root.show-patches;
                                            x: p.left * parent.width; y: p.top * parent.height;
                                            width: p.wide * parent.width; height: p.high * parent.height;
                                            background: white; clip: true;
                                            Text { text: p.label; color: black; font-size: max(1px, min(parent.height * 0.92, parent.width / max(1, p.label.character-count))); vertical-alignment: center; }
                                        }
                                    }
                                    if root.preflight-report != "" : TextEdit { text: root.preflight-report; read-only: true; wrap: word-wrap; min-height: 100px; }
                                }
                            }
                        }
                    }

                    // ===================== SHARED LANG & STYLE BAR (PAGE 0 & 3) =====================
                    if root.page == 0 || root.page == 3 : Card {
                        VerticalLayout {
                            padding: 12px; spacing: 10px;
                            HorizontalLayout {
                                spacing: 8px;
                                Text { text: root.tr("源语言", "Source"); font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                ComboBox { model: root.languages; current-index <=> root.src; min-width: 140px; selected => { root.draft-dirty(); } }
                                IconBtn {
                                    cmds: "M7 7h11l-3-3 M17 17H6l3 3";
                                    enabled: root.src > 0 && !root.busy;
                                    clicked => { root.action("swap"); root.draft-dirty(); }
                                }
                                Text { text: root.tr("目标语言", "Target"); font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                ComboBox { model: root.languages; current-index <=> root.dst; min-width: 140px; selected => { root.draft-dirty(); } }
                                Rectangle { horizontal-stretch: 1; }
                                Text { text: root.tr("模型", "Model"); font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                if root.page == 3 && root.pdf-mode : Text { text: "Index-Nailong-9B"; vertical-alignment: center; font-weight: 600; color: Theme.accent; }
                                if root.page != 3 || !root.pdf-mode : ComboBox {
                                    model: [
                                        "Index-Translate-35B-A3B",
                                        "Index-Translate-9B",
                                        "Index-Translate-2B",
                                        "Index-Nailong-9B",
                                        root.custom == "" ? root.tr("备用模型", "Custom") : root.tr("备用 · ", "Custom · ") + root.custom
                                    ];
                                    current-index <=> root.model;
                                    min-width: 195px;
                                    selected => { root.draft-dirty(); }
                                }
                            }
                            // Horizontal Style Chip Bar matching original StyleChipBar!
                            if root.page == 0 : HorizontalLayout {
                                spacing: 8px;
                                Text { text: root.tr("风格", "Style"); font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                for sname[i] in root.style-names : Chip {
                                    label: sname;
                                    active: root.style-index == i;
                                    clicked => {
                                        root.style-index = i;
                                        root.instruction = root.style-prompts[i];
                                        root.draft-dirty();
                                    }
                                }
                                Rectangle { horizontal-stretch: 1; }
                                IconBtn {
                                    cmds: "M4 20h4l11-11-4-4L4 16v4z M13 7l4 4";
                                    active: root.show-style-editor;
                                    clicked => { root.show-style-editor = !root.show-style-editor; }
                                }
                            }
                            if root.page == 0 : LineEdit {
                                text <=> root.instruction;
                                placeholder-text: root.tr("可选指令：例如「保持简洁」「面向开发者」「术语按术语表」", "Optional instructions (e.g. concise, developer-focused)");
                                edited => { root.draft-dirty(); }
                            }
                            if root.page == 0 && root.show-style-editor : HorizontalLayout {
                                spacing: 8px;
                                LineEdit { text <=> root.edit-style-name; placeholder-text: root.tr("自定义风格名", "Style name"); width: 150px; }
                                LineEdit { text <=> root.edit-style-prompt; placeholder-text: root.tr("风格提示词内容", "Style prompt"); }
                                Button { text: root.tr("保存风格", "Save"); primary: true; clicked => { root.action("style-save"); } }
                                Button { text: root.tr("删除当前风格", "Delete"); clicked => { root.action("style-delete"); } }
                            }
                            if root.page == 0 && root.show-url-bar : HorizontalLayout {
                                spacing: 8px;
                                LineEdit { text <=> root.image-url; placeholder-text: "https://example.com/picture.png"; accepted => { root.action("attach-url"); } }
                                Button { text: root.tr("加载图片链接", "Load URL"); primary: true; enabled: !root.busy && root.image-url != "" && root.model != 3; clicked => { root.action("attach-url"); } }
                            }
                        }
                    }

                    // ===================== PAGE 0: TRANSLATE =====================
                    if root.page == 0 : VerticalLayout {
                        spacing: 12px;
                        vertical-stretch: 1;
                        HorizontalLayout {
                            spacing: 12px;
                            vertical-stretch: 1;
                            // Source Card
                            Card {
                                min-width: 0px; preferred-width: 0px; horizontal-stretch: 1;
                                VerticalLayout {
                                    spacing: 0px;
                                    HorizontalLayout {
                                        padding-left: 16px; padding-right: 10px; padding-top: 8px; padding-bottom: 8px;
                                        spacing: 4px;
                                        Text { text: root.tr("原文", "Source"); font-size: 13px; font-weight: 700; color: Theme.text; vertical-alignment: center; }
                                        Text { text: "  " + root.tr("Ctrl+Enter 翻译 · 可拖入图片/文件", "Ctrl+Enter · Drag & drop"); overflow: elide; font-size: 11px; color: Theme.muted; vertical-alignment: center; }
                                        Rectangle { horizontal-stretch: 1; }
                                        // 5 crisp Fluent icon buttons matching original TranslatePage!
                                        IconBtn {
                                            cmds: "M4 5h16v14H4z M8.5 10a1.5 1.5 0 1 0 0-.01 M4 16l4-4 3 3 4-4 5 5";
                                            enabled: !root.busy && root.model != 3;
                                            active: root.attached;
                                            clicked => { root.action("attach"); }
                                        }
                                        IconBtn {
                                            cmds: "M6 2v4H2 M18 2v4h4 M6 22v-4H2 M18 22v-4h4 M7 7h10v10H7z";
                                            enabled: !root.busy;
                                            clicked => { root.action("select"); }
                                        }
                                        IconBtn {
                                            cmds: "M10 13a4 4 0 0 0 5.6 0l2.8-2.8a4 4 0 0 0-5.6-5.6L11 6.4 M14 11a4 4 0 0 0-5.6 0L5.6 13.8a4 4 0 0 0 5.6 5.6L13 17.6";
                                            enabled: !root.busy && root.model != 3;
                                            active: root.show-url-bar;
                                            clicked => { root.show-url-bar = !root.show-url-bar; }
                                        }
                                        if root.attached : IconBtn {
                                            cmds: "M4 7h16 M9 7V4h6v3 M7 7l1 13h8l1-13";
                                            enabled: !root.busy;
                                            active-color: Theme.danger;
                                            clicked => { root.action("detach"); }
                                        }
                                        IconBtn {
                                            cmds: "M9 4h6v3H9z M7 5H5v16h14V5h-2";
                                            enabled: !root.busy;
                                            clicked => { root.action("paste"); }
                                        }
                                        IconBtn {
                                            cmds: "M5 19h14 M7 15l7-10 4 3-7 10H7z";
                                            enabled: !root.busy;
                                            clicked => { root.original = ""; root.translated = ""; root.action("detach"); root.draft-dirty(); }
                                        }
                                    }
                                    Divider {}
                                    if root.attached : Rectangle {
                                        height: clamp(root.picture.height * 1phx, 64px, 220px);
                                        background: Theme.card-alt;
                                        Image {
                                            width: min(parent.width, root.picture.width * 1phx);
                                            height: min(parent.height, root.picture.height * 1phx);
                                            x: (parent.width - self.width) / 2;
                                            y: (parent.height - self.height) / 2;
                                            source: root.picture;
                                            image-fit: contain;
                                        }
                                    }
                                    FocusScope {
                                        vertical-stretch: 1; horizontal-stretch: 1;
                                        key-pressed(e) => {
                                            if e.text == Key.Return && e.modifiers.control {
                                                if !root.busy { root.action("translate"); }
                                                return accept;
                                            }
                                            if e.text == Key.Escape && root.busy-page == 0 {
                                                root.action("stop");
                                                return accept;
                                            }
                                            return reject;
                                        }
                                        TextEdit {
                                            width: 100%; height: 100%;
                                            text <=> root.original;
                                            key-pressed(e) => {
                                                if e.modifiers.control && !e.modifiers.shift && (e.text == "v" || e.text == "V") && root.has-image() {
                                                    root.action("paste");
                                                    return accept;
                                                }
                                                return reject;
                                            }
                                            wrap: word-wrap;
                                            edited => { root.draft-dirty(); }
                                        }
                                    }
                                    Divider {}
                                    HorizontalLayout {
                                        padding-left: 16px; padding-right: 14px; padding-top: 6px; padding-bottom: 6px;
                                        Text {
                                            text: root.original.character-count + root.tr(" 字 · 上限 ", " chars · max ") + (root.model == 3 ? "96,000" : "12,000");
                                            font-size: 11px; color: Theme.muted; vertical-alignment: center;
                                        }
                                        Rectangle { horizontal-stretch: 1; }
                                        if root.attached : Text { text: root.tr("已附加图片", "Image attached"); font-size: 11px; color: Theme.accent; vertical-alignment: center; }
                                    }
                                }
                            }
                            // Translation Card
                            Card {
                                min-width: 0px; preferred-width: 0px; horizontal-stretch: 1;
                                VerticalLayout {
                                    spacing: 0px;
                                    HorizontalLayout {
                                        padding-left: 16px; padding-right: 10px; padding-top: 8px; padding-bottom: 8px;
                                        Text { text: root.tr("译文", "Translation"); font-size: 13px; font-weight: 700; color: Theme.text; vertical-alignment: center; }
                                        Rectangle { horizontal-stretch: 1; }
                                        IconBtn {
                                            cmds: "M9 9h10v11H9z M5 15H4V4h11v1";
                                            enabled: root.translated != "";
                                            clicked => { root.action("copy"); }
                                        }
                                    }
                                    Divider {}
                                    TextEdit { text <=> root.translated; wrap: word-wrap; read-only: true; vertical-stretch: 1; }
                                    Divider {}
                                    HorizontalLayout {
                                        padding-left: 14px; padding-right: 14px; padding-top: 6px; padding-bottom: 6px;
                                        spacing: 8px;
                                        Rectangle { width: 8px; height: 16px; StatusDot { y: 4px; kind: root.status-kind; } }
                                        Text { text: root.status; font-size: 11px; color: Theme.muted; overflow: elide; vertical-alignment: center; }
                                        Rectangle { horizontal-stretch: 1; }
                                        if root.elapsed != "" : Text { text: root.elapsed; font-size: 11px; color: Theme.muted; vertical-alignment: center; }
                                    }
                                }
                            }
                        }
                        // Bottom Action Bar matching original TranslatePage!
                        HorizontalLayout {
                            spacing: 10px;
                            Button {
                                text: root.tr("翻译", "Translate");
                                primary: true;
                                enabled: !root.busy && (root.original != "" || root.attached) && (!root.attached || root.model != 3);
                                clicked => { root.action("translate"); }
                            }
                            Button {
                                text: root.tr("停止", "Stop");
                                enabled: root.busy-page == 0;
                                clicked => { root.action("stop"); }
                            }
                            Rectangle { horizontal-stretch: 1; }
                            Chip {
                                label: root.pin ? root.tr("已置顶", "Pinned") : root.tr("窗口置顶", "Pin");
                                icon-cmds: "M12 17v5 M8 3h8l-1 6 3 3H6l3-3-1-6z";
                                active: root.pin;
                                clicked => { root.pin = !root.pin; }
                            }
                            Chip {
                                label: root.monitoring ? root.tr("监听中", "Watching") : root.tr("监听剪贴板", "Watch clipboard");
                                icon-cmds: "M9 4h6v3H9z M7 5H5v16h14V5h-2 M9 13l2 2 4-4";
                                active: root.monitoring;
                                clicked => { root.monitoring = !root.monitoring; }
                            }
                        }
                    }

                    // ===================== PAGE 1 & 2 HEADER / SEARCH =====================
                    if root.page == 1 : HorizontalLayout {
                        spacing: 10px;
                        Text { text: root.tr("历史记录", "History"); font-size: 20px; font-weight: 700; color: Theme.text; vertical-alignment: center; }
                        Text { text: root.history-count + root.tr(" 条", " items"); font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                        Rectangle { horizontal-stretch: 1; }
                        LineEdit {
                            text <=> root.keyword; placeholder-text: root.tr("搜索原文、译文或来源程序", "Search text or source app"); width: 260px;
                            edited => { root.search-history(false); }
                            accepted => { root.search-history(true); }
                        }
                        Button { text: root.tr("查询", "Find"); clicked => { root.search-history(true); } }
                        Button { text: root.tr("清空全部", "Clear all"); clicked => { root.action("purge"); } }
                    }
                    if root.page == 2 : HorizontalLayout {
                        spacing: 8px;
                        Text { text: root.tr("术语表", "Glossary"); font-size: 20px; font-weight: 700; color: Theme.text; vertical-alignment: center; }
                        Rectangle { horizontal-stretch: 1; }
                        LineEdit { text <=> root.keyword; placeholder-text: root.tr("筛选术语", "Filter terms"); width: 220px; accepted => { root.action("refresh"); } }
                        Button { text: root.tr("查询", "Find"); clicked => { root.action("refresh"); } }
                        Button { text: root.tr("导入", "Import"); enabled: !root.busy; clicked => { root.action("load-terms"); } }
                        Button { text: root.tr("导出", "Export"); enabled: !root.busy; clicked => { root.action("save-terms"); } }
                        Button { text: root.tr("删除所选", "Delete"); enabled: root.selected >= 0; clicked => { root.action("delete"); } }
                    }

                    // ===================== PAGE 2: GLOSSARY CONTROLS =====================
                    if root.page == 2 : Card {
                        VerticalLayout {
                            padding: 12px; spacing: 10px;
                            HorizontalLayout {
                                spacing: 8px;
                                Text { text: root.tr("分组", "Group"); font-size: 12px; color: Theme.muted; vertical-alignment: center; }
                                ComboBox {
                                    model: root.glossary-groups;
                                    current-index <=> root.glossary-group-index;
                                    width: 150px;
                                    selected => { root.action("select-group"); }
                                }
                                LineEdit { text <=> root.group-name; placeholder-text: root.tr("新分组名 / 重命名", "Group name"); width: 150px; }
                                Button { text: root.tr("新建分组", "New"); clicked => { root.action("group-create"); } }
                                Button { text: root.tr("重命名", "Rename"); clicked => { root.action("group-rename"); } }
                                Button { text: root.tr("删除分组", "Delete"); clicked => { root.action("group-delete"); } }
                                Button { text: root.tr("启用", "Enable"); clicked => { root.action("enable"); } }
                                Button { text: root.tr("停用", "Disable"); clicked => { root.action("disable"); } }
                                Rectangle { horizontal-stretch: 1; }
                            }
                            HorizontalLayout {
                                spacing: 8px;
                                LineEdit { text <=> root.term; placeholder-text: root.tr("术语原文", "Term"); edited => { root.term-changed(); } }
                                LineEdit { text <=> root.meaning; placeholder-text: root.tr("目标译法", "Translation"); }
                                Button { text: root.tr("添加", "Add"); primary: true; clicked => { root.action("term"); } }
                            }
                            HorizontalLayout {
                                spacing: 12px;
                                FluentSwitch { label: root.tr("同时生成复数", "Plural"); checked <=> root.plural; toggled => { root.term-changed(); } }
                                FluentSwitch { label: root.tr("同时生成过去式", "Past tense"); checked <=> root.past; toggled => { root.term-changed(); } }
                                Text { text: root.inflection-preview; font-size: 12px; color: Theme.accent; vertical-alignment: center; overflow: elide; }
                                Rectangle { horizontal-stretch: 1; }
                            }
                        }
                    }

                    // ===================== PAGE 3: BATCH & PDF =====================
                    if root.page == 3 : HorizontalLayout {
                        spacing: 8px;
                        Text { text: root.pdf-mode ? root.tr("PDF 长文翻译", "PDF Long Text") : root.tr("批量工作台", "Batch Workbench"); font-size: 18px; font-weight: 700; color: Theme.text; vertical-alignment: center; }
                        Rectangle { horizontal-stretch: 1; }
                        Button { text: root.pdf-mode ? root.tr("+ 打开 PDF", "+ Open PDF") : root.tr("+ 添加文件", "+ Add files"); primary: true; enabled: !root.busy; clicked => { root.action(root.pdf-mode ? "pdf-import" : "import"); } }
                        FluentSwitch { label: root.tr("导入保留版式 (OCR)", "Layout OCR"); checked <=> root.preserve-layout; enabled: !root.busy; }
                        if !root.pdf-mode : Button { text: root.tr("+ 添加文件夹", "+ Add folder"); enabled: !root.busy; clicked => { root.action("import-folder"); } }
                        if !root.pdf-mode : Button { text: root.tr("移除任务", "Delete job"); enabled: (!root.busy || root.batch-running) && root.job-id != ""; clicked => { root.action("delete"); } }
                        if !root.pdf-mode : Button { text: root.tr("清空队列", "Clear all"); enabled: (!root.busy || root.batch-running) && root.jobs.length > 0; clicked => { root.action("clear-jobs"); } }
                    }
                    if root.page == 3 : HorizontalLayout {
                        spacing: 6px;
                        Button { text: root.tr("开始 / 继续", "Resume"); primary: true; enabled: !root.busy && root.job-id != ""; clicked => { root.action("run"); } }
                        Button { text: root.tr("暂停", "Pause"); enabled: root.batch-running && root.batch-control == ""; clicked => { root.action("pause"); } }
                        Button { text: root.tr("终止", "Stop"); enabled: root.batch-running && root.batch-control != "stop"; clicked => { root.action("stop"); } }
                        Button { text: root.tr("重试失败", "Retry"); enabled: !root.busy && root.job-id != ""; clicked => { root.action("failed"); } }
                        Button { text: root.tr("重翻告警", "Warnings"); enabled: !root.busy && root.job-id != ""; clicked => { root.action("warn"); } }
                        FluentSwitch { label: root.tr("双语对照", "Bilingual"); checked <=> root.dual; }
                        Button { text: root.tr("导出", "Export"); enabled: root.job-id != ""; clicked => { root.action("export"); } }
                        if root.can-remove-segments : Button {
                            text: root.tr("移除选段", "Remove") + " (" + root.marked-count + ")";
                            enabled: root.marked-count > 0 && (!root.busy || root.batch-running);
                            clicked => { root.action("remove-segments"); }
                        }
                        Rectangle { horizontal-stretch: 1; }
                    }
                    if root.page == 3 && !root.pdf-mode : HorizontalLayout {
                        spacing: 6px;
                        for flabel[i] in [root.tr("全部", "All"), root.tr("待翻", "Pending"), root.tr("失败", "Failed"), root.tr("占位符告警", "Warnings"), root.tr("已完成", "Done")] : Chip {
                            label: flabel;
                            active: root.batch-filter == i;
                            clicked => { root.reset-marks(); root.batch-filter = i; root.action("refresh"); }
                        }
                        Rectangle { horizontal-stretch: 1; }
                        Chip { label: root.tr("长文对照", "Compare"); active: root.comparison; clicked => { root.comparison = !root.comparison; } }
                        Button { text: root.tr("校对 JSON", "JSON"); enabled: root.job-id != "" && !root.busy; clicked => { root.action("json"); } }
                        Button { text: root.tr("校对 CSV", "CSV"); enabled: root.job-id != "" && !root.busy; clicked => { root.action("csv"); } }
                        Button { text: root.tr("回填", "Apply"); enabled: root.job-id != "" && !root.busy; clicked => { root.action("review"); } }
                    }
                    if root.page == 3 && root.comparison : HorizontalLayout {
                        spacing: 10px;
                        Card {
                            horizontal-stretch: 1;
                            VerticalLayout {
                                padding: 10px; spacing: 6px;
                                Text { text: root.tr("原文", "Source") + "   " + root.segment.character-count + (root.pdf-mode ? " / 96,000" : ""); font-size: 12px; color: Theme.muted; }
                                if root.selected >= 0 && root.preview.width > 0 : Image { source: root.preview; image-fit: contain; height: 110px; }
                                TextEdit { text: root.segment; wrap: word-wrap; read-only: true; }
                            }
                        }
                        Card {
                            horizontal-stretch: 1;
                            VerticalLayout {
                                padding: 10px; spacing: 6px;
                                Text { text: root.tr("译文", "Translation") + "   " + root.review.character-count; font-size: 12px; color: Theme.muted; }
                                TextEdit { text <=> root.review; wrap: word-wrap; read-only: root.busy; }
                            }
                        }
                    }
                    if root.page == 1 : HorizontalLayout {
                        vertical-stretch: 1; spacing: 12px;
                        Card {
                            horizontal-stretch: 1;
                            if root.history-items.length == 0 : Text {
                                text: root.keyword == "" ? root.tr("暂无翻译记录", "No translations yet") : root.tr("没有匹配的记录", "No matches");
                                color: Theme.muted; horizontal-alignment: center; vertical-alignment: center;
                            }
                            ListView {
                                width: 100%; height: 100%;
                                for item[i] in root.history-items : Rectangle {
                                    height: 84px; clip: true;
                                    background: root.selected == i ? Theme.accent-soft : hit.has-hover ? Theme.card-alt : Theme.card-bg;
                                    animate background { duration: 100ms; easing: ease-out; }
                                    if item.thumb.width > 0 : Image { x: 12px; y: 14px; width: 56px; height: 56px; source: item.thumb; image-fit: contain; }
                                    Rectangle {
                                        x: item.thumb.width > 0 ? 80px : 14px; width: parent.width - self.x - 18px;
                                        Text { y: 9px; width: 100%; height: 20px; text: item.source; font-weight: 600; font-size: 13px; color: Theme.text; overflow: elide; }
                                        Text { y: 31px; width: 100%; height: 20px; text: item.result; font-size: 13px; color: Theme.text; overflow: elide; }
                                        Text { y: 55px; width: 100%; height: 18px; text: item.meta; font-size: 11px; color: Theme.muted; overflow: elide; }
                                    }
                                    Divider { y: parent.height - 1px; }
                                    hit := TouchArea {
                                        clicked => { root.selected = i; root.choose(i); }
                                        double-clicked => { if !root.busy { root.selected = i; root.action("restore"); } }
                                    }
                                }
                            }
                        }
                        if root.history-detail && root.selected >= 0 : VerticalLayout {
                            horizontal-stretch: 1; spacing: 6px;
                            Text { text: root.tr("原文", "Source") + "  ·  " + root.segment.character-count; color: Theme.muted; }
                            TextEdit { text: root.segment; wrap: word-wrap; read-only: true; vertical-stretch: 1; }
                            Text { text: root.tr("译文", "Translation") + "  ·  " + root.review.character-count; color: Theme.muted; }
                            TextEdit { text: root.review; wrap: word-wrap; read-only: true; vertical-stretch: 1; }
                        }
                    }
                    if root.page == 2 || root.page == 3 : HorizontalLayout {
                        vertical-stretch: root.page == 3 && root.comparison ? 0 : 1;
                        preferred-height: root.page == 3 && root.comparison ? 120px : 290px;
                        spacing: 10px;
                        if root.page == 3 : Card {
                            width: 225px;
                            ListView {
                                width: 100%; height: 100%;
                                for title[i] in root.jobs : Rectangle {
                                    height: 40px;
                                    Button { x: 6px; y: 4px; width: parent.width - 12px; height: 32px; text: title; enabled: !root.busy || root.batch-running; clicked => { root.select-job(i); } }
                                }
                            }
                        }
                        Card {
                            horizontal-stretch: 1;
                            ListView {
                                width: 100%; height: 100%;
                                for value[i] in root.rows : Rectangle {
                                    background: root.selected == i ? Theme.accent-soft : mod(i, 2) == 0 ? Theme.card-bg : Theme.card-alt;
                                    animate background { duration: 110ms; easing: ease-out; }
                                    height: 58px; clip: true;
                                    if root.can-remove-segments : CheckBox {
                                        x: 8px; y: (parent.height - self.height) / 2;
                                        checked: root.marks[i];
                                        toggled => { root.mark-unit(i, false); }
                                    }
                                    Text { x: root.can-remove-segments ? 40px : 12px; width: parent.width - self.x - 12px; height: 100%; text: value; color: Theme.text; font-size: 12px; wrap: word-wrap; overflow: elide; vertical-alignment: center; }
                                    Divider { y: parent.height - 1px; }
                                    TouchArea {
                                        x: root.can-remove-segments ? 38px : 0px;
                                        width: parent.width - self.x;
                                        pointer-event(e) => {
                                            if root.can-remove-segments && e.kind == PointerEventKind.down && e.button == PointerEventButton.left {
                                                if e.modifiers.control || e.modifiers.shift {
                                                    root.mark-unit(i, e.modifiers.shift);
                                                } else {
                                                    root.mark-anchor = i;
                                                }
                                            }
                                        }
                                        clicked => { root.selected = i; root.choose(i); }
                                        double-clicked => {
                                            if root.page == 3 { root.comparison = true; }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if root.page == 1 : HorizontalLayout {
                        spacing: 8px;
                        Button { text: root.history-detail ? root.tr("收起全文", "Hide details") : root.tr("查看全文", "Details"); enabled: root.selected >= 0; clicked => { root.history-detail = !root.history-detail; } }
                        Button { text: root.tr("复制译文", "Copy"); enabled: root.selected >= 0; clicked => { root.action("copy-history"); } }
                        Button { text: root.tr("载入翻译页", "Load to Translate"); primary: true; enabled: root.selected >= 0 && !root.busy; clicked => { root.action("restore"); } }
                        Button { text: root.tr("删除", "Delete"); enabled: root.selected >= 0; clicked => { root.action("delete"); } }
                        Rectangle { horizontal-stretch: 1; }
                        Button { text: "‹"; enabled: root.history-page > 0; clicked => { root.history-page -= 1; root.action("refresh"); } }
                        Text { text: (root.history-page + 1) + " / " + max(1, ceil(root.history-count / 30)); color: Theme.muted; vertical-alignment: center; }
                        Button { text: "›"; enabled: (root.history-page + 1) * 30 < root.history-count; clicked => { root.history-page += 1; root.action("refresh"); } }
                    }
                    if root.page == 3 : HorizontalLayout {
                        spacing: 6px;
                        if !root.comparison && root.selected >= 0 && root.preview.width > 0 : Image { source: root.preview; width: 120px; height: 84px; image-fit: contain; }
                        if !root.comparison : LineEdit { text <=> root.review; placeholder-text: root.tr("双击条目或在此校对译文", "Review translation"); }
                        if root.pdf-mode : Button { text: "‹"; enabled: !root.busy && root.selected > 0; clicked => { root.selected -= 1; root.choose(root.selected); } }
                        if root.pdf-mode : Text { text: (root.selected + 1) + " / " + root.rows.length; color: Theme.muted; vertical-alignment: center; }
                        if root.pdf-mode : Button { text: "›"; enabled: !root.busy && root.selected + 1 < root.rows.length; clicked => { root.selected += 1; root.choose(root.selected); } }
                        Button { text: root.tr("保存校对", "Save"); enabled: root.selected >= 0 && !root.busy; clicked => { root.action("edit"); } }
                        Button { text: root.tr("暂停分段", "Hold"); enabled: root.selected >= 0; clicked => { root.action("hold"); } }
                        Button { text: root.tr("恢复分段", "Resume"); enabled: root.selected >= 0; clicked => { root.action("resume"); } }
                        Button { text: root.tr("重试此条", "Retry one"); enabled: root.selected >= 0 && !root.busy; clicked => { root.action("one"); } }
                    }

                    // ===================== PAGE 4: SETTINGS =====================
                    if root.page == 4 : ScrollView {
                        vertical-stretch: 1;
                        horizontal-scrollbar-policy: always-off;
                        content-width: self.visible-width;
                        VerticalLayout {
                            width: parent.visible-width;
                            spacing: 14px; padding-right: 14px;
                            Text { text: root.tr("设置", "Settings"); font-size: 20px; font-weight: 700; color: Theme.text; }

                            // Card 1: 外观 / Appearance
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 8px;
                                    Text { text: root.tr("外观", "Appearance"); font-size: 14px; font-weight: 700; color: Theme.text; }
                                    SettingRow {
                                        title: root.tr("深色主题", "Dark theme");
                                        subtitle: root.tr("切换深色 / 浅色界面（也可随时按 Ctrl+Shift+D）", "Switch light / dark theme (Ctrl+Shift+D)");
                                        FluentSwitch { checked <=> root.dark; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("界面语言 (English)", "Interface language (English)");
                                        subtitle: root.tr("关闭为简体中文，开启为 English", "Toggle between Simplified Chinese and English");
                                        FluentSwitch { checked <=> root.english; }
                                    }
                                }
                            }

                            // Card 2: 翻译服务 / Service
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 8px;
                                    Text { text: root.tr("翻译服务", "Translation Service"); font-size: 14px; font-weight: 700; color: Theme.text; }
                                    Text { text: root.tr("免费公网接口，无需 API Key；如接口调整，可在这里修改地址。", "Free public endpoint, no API key required."); font-size: 11px; color: Theme.muted; }
                                    SettingRow {
                                        title: root.tr("公网接口地址", "Public API Base");
                                        subtitle: root.tr("留空使用默认 Bilibili Index-Translate 接口", "Leave empty for default endpoint");
                                        LineEdit { text <=> root.api-base; placeholder-text: "https://index-translate.bilibili.com/v1"; width: 280px; }
                                        Button { text: root.tr("恢复默认", "Reset"); clicked => { root.api-base = ""; } }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("默认模型", "Default Model");
                                        subtitle: root.tr("35B 质量最高，9B 均衡，2B 最快，Nailong-9B 专用于长文", "Choose default translation model");
                                        ComboBox {
                                            model: [
                                                "Index-Translate-35B-A3B",
                                                "Index-Translate-9B",
                                                "Index-Translate-2B",
                                                "Index-Nailong-9B",
                                                root.custom == "" ? root.tr("备用模型", "Custom") : root.tr("备用 · ", "Custom · ") + root.custom
                                            ];
                                            current-index <=> root.model;
                                            width: 220px;
                                        }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("请求超时（秒）", "Request Timeout (s)");
                                        subtitle: root.tr("单次翻译请求最大等待时间（10–300 秒）", "Maximum wait time per request (10–300s)");
                                        SpinBox { minimum: 10; maximum: 300; value <=> root.timeout-sec; width: 120px; }
                                    }
                                }
                            }

                            // Card 3: 翻译选项 / Behaviour
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 8px;
                                    Text { text: root.tr("翻译行为", "Translation Options"); font-size: 14px; font-weight: 700; color: Theme.text; }
                                    SettingRow {
                                        title: root.tr("流式输出", "Streaming");
                                        subtitle: root.tr("边生成边显示译文，关闭后等待整段返回", "Display tokens as they arrive");
                                        FluentSwitch { checked <=> root.streaming; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("启用术语表", "Use Glossary");
                                        subtitle: root.tr("自动将匹配到的启用分组术语注入翻译请求", "Inject matched glossary terms automatically");
                                        FluentSwitch { checked <=> root.glossary-on; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("历史记录上限（条）", "History Limit");
                                        subtitle: root.tr("超出上限自动清理最早记录，0 表示不保留", "Max saved history entries (0 = disabled)");
                                        SpinBox { minimum: 0; maximum: 5000; value <=> root.keep-history; width: 120px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("采样温度 (Temperature)", "Temperature");
                                        subtitle: root.tr("0.0 最稳定一致，调高（如 0.3）表达更灵活", "0.0 for deterministic output");
                                        LineEdit { text <=> root.temperature; width: 120px; placeholder-text: "0.0"; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("默认附加指令", "Default Instruction");
                                        subtitle: root.tr("作为附加约束发送给模型，留空则不附加", "Optional global prompt instruction");
                                        LineEdit { text <=> root.instruction; width: 320px; placeholder-text: root.tr("例如：保持简洁；保留 Markdown 结构", "e.g. Keep concise"); }
                                    }
                                }
                            }

                            // Card 4: 翻译底座（缓存 / 限流 / 降级）
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 8px;
                                    Text { text: root.tr("翻译底座（缓存 / 限流 / 降级）", "Translation Core (Cache / Rate / Fallback)"); font-size: 14px; font-weight: 700; color: Theme.text; }
                                    SettingRow {
                                        title: root.tr("结果缓存", "Result Cache");
                                        subtitle: root.tr("相同原文与参数直接命中本地 SQLite 缓存，毫秒返回", "Reuse cached translations locally");
                                        FluentSwitch { checked <=> root.cache; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("缓存有效期（天）", "Cache TTL (days)");
                                        subtitle: root.tr("过期后重新请求；命中的条目会刷新时间（1–90 天）", "Days before cached entries expire");
                                        SpinBox { minimum: 1; maximum: 90; value <=> root.cache-ttl; width: 120px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("自动降级 (35B → 9B → 2B)", "Auto Fallback");
                                        subtitle: root.tr("超时 / 429 / 5xx 时依次尝试更小模型；已流出译文则不再切换", "Fallback to smaller models on error");
                                        FluentSwitch { checked <=> root.fallback; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("首字等待超时（秒）", "First Token Wait (s)");
                                        subtitle: root.tr("超过设定秒数未收到首字时自动降级，0 表示不限", "Seconds before switching model (0 = off)");
                                        SpinBox { minimum: 0; maximum: 600; value <=> root.delay; enabled: root.fallback; width: 120px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("批量任务并发数", "Batch Concurrency");
                                        subtitle: root.tr("批量工作台同时翻译的分段数（1–3）", "Concurrent batch segments (1–3)");
                                        SpinBox { minimum: 1; maximum: 3; value <=> root.parallel; width: 120px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("管道并发上限", "Pipeline Max Concurrency");
                                        subtitle: root.tr("全局同时进行的翻译请求上限（1–8）", "Global concurrent translation requests");
                                        SpinBox { minimum: 1; maximum: 8; value <=> root.rate-concurrency; width: 120px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("请求最小间隔（秒）", "Min Request Interval (s)");
                                        subtitle: root.tr("两次请求之间至少间隔的时间，0 表示不限", "Minimum gap between requests");
                                        LineEdit { text <=> root.rate-interval; width: 120px; placeholder-text: "0.25"; }
                                    }
                                }
                            }

                            // Card 5: 系统集成与全局快捷键
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 8px;
                                    Text { text: root.tr("系统集成与全局快捷键", "System Integration & Hotkeys"); font-size: 14px; font-weight: 700; color: Theme.text; }
                                    SettingRow {
                                        title: root.tr("开机自动启动", "Start at Login");
                                        subtitle: root.tr("登录 Windows 时静默启动到后台", "Launch automatically on Windows sign-in");
                                        FluentSwitch { checked <=> root.startup; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("关闭窗口时收进托盘", "Minimize to Tray on Close");
                                        subtitle: root.tr("保持全局快捷键与本地代理在后台继续运行", "Keep hotkeys and proxy active in background");
                                        FluentSwitch { checked <=> root.tray-hide; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("悬浮译文窗", "Floating Popup Window");
                                        subtitle: root.tr("划词与截屏翻译完成后以置顶浮窗显示结果", "Show quick results in an always-on-top popup");
                                        FluentSwitch { checked <=> root.floating; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("截屏结果显示方式", "Capture Result Target");
                                        subtitle: root.tr("选「浮窗」后框选完直接在旁出译文，不打断当前窗口", "Choose floating popup or main window");
                                        ComboBox { model: [root.tr("浮窗（不切窗口）", "Floating popup"), root.tr("主窗口", "Main window")]; current-index <=> root.capture-target; width: 180px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("记录来源进程", "Record Source Process");
                                        subtitle: root.tr("在历史记录中标记划词/剪贴板翻译来自哪个程序", "Save foreground app name in history");
                                        FluentSwitch { checked <=> root.record-source; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("框选截屏快捷键", "Snip OCR Hotkey");
                                        subtitle: root.tr("任意窗口按下即可框选屏幕区域进行 OCR 翻译", "Global shortcut for screen snip translation");
                                        HotkeyField {
                                            slot: 1; value: root.shot-hotkey;
                                            recording <=> root.hotkey-slot; english: root.english;
                                            capture(k, m) => { root.capture-key(k, m); }
                                        }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("全局划词翻译", "Selection Translate Hotkey");
                                        subtitle: root.tr("选中文字后按下快捷键即可弹出浮窗翻译", "Translate selected text in any app");
                                        FluentSwitch { checked <=> root.popup-enabled; }
                                        HotkeyField {
                                            slot: 2; value: root.popup-hotkey; enabled: root.popup-enabled;
                                            recording <=> root.hotkey-slot; english: root.english;
                                            capture(k, m) => { root.capture-key(k, m); }
                                        }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("输入框原地替换", "In-Place Replace Hotkey");
                                        subtitle: root.tr("翻译选中文字并直接写回当前输入框", "Replace selected text with translation");
                                        FluentSwitch { checked <=> root.replace-enabled; }
                                        HotkeyField {
                                            slot: 3; value: root.replace-hotkey; enabled: root.replace-enabled;
                                            recording <=> root.hotkey-slot; english: root.english;
                                            capture(k, m) => { root.capture-key(k, m); }
                                        }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("唤起主窗口快捷键", "Show Main Window Hotkey");
                                        subtitle: root.hotkey-status == "" ? root.tr("从后台或托盘一键唤起主界面", "Bring main window to front") : root.hotkey-status;
                                        HotkeyField {
                                            slot: 4; value: root.show-hotkey;
                                            recording <=> root.hotkey-slot; english: root.english;
                                            capture(k, m) => { root.capture-key(k, m); }
                                        }
                                        Button { text: root.tr("应用快捷键", "Apply"); primary: true; clicked => { root.action("apply-hotkeys"); } }
                                    }
                                }
                            }

                            // Card 6: 本地 OpenAI 兼容代理
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 8px;
                                    Text { text: root.tr("本地 OpenAI 兼容代理", "Local OpenAI-Compatible Proxy"); font-size: 14px; font-weight: 700; color: Theme.text; }
                                    Text { text: root.tr("供沉浸式翻译等第三方插件接入，自动复用术语表、缓存与限流降级。", "Connect Immersive Translate or any OpenAI client to 127.0.0.1."); font-size: 11px; color: Theme.muted; }
                                    SettingRow {
                                        title: root.tr("监听端口 (127.0.0.1)", "Listen Port");
                                        subtitle: "http://127.0.0.1:" + root.port + "/v1";
                                        SpinBox { value <=> root.port; minimum: 1024; maximum: 65535; enabled: !root.online; width: 120px; }
                                        Button { text: root.online ? root.tr("停止代理", "Stop") : root.tr("启动代理", "Start"); primary: !root.online; clicked => { root.action("proxy"); } }
                                        Button { text: root.tr("复制地址", "Copy URL"); clicked => { root.action("copy-proxy-url"); } }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("启动时自动开启代理", "Auto-start Proxy");
                                        subtitle: root.stats == "" ? root.tr("打开客户端后自动监听本地端口", "Start proxy automatically on launch") : root.stats;
                                        Button { text: root.tr("刷新统计", "Stats"); clicked => { root.action("stats"); } }
                                        FluentSwitch { checked <=> root.auto-start; }
                                    }
                                }
                            }

                            // Card 7: 代理优化与备用端点
                            Card {
                                VerticalLayout {
                                    padding: 18px; spacing: 8px;
                                    Text { text: root.tr("代理优化与备用端点", "Proxy Optimization & Backup Endpoint"); font-size: 14px; font-weight: 700; color: Theme.text; }
                                    SettingRow {
                                        title: root.tr("代理最大并发数", "Proxy Max Concurrency");
                                        subtitle: root.tr("限制网页批量翻译同时发往上游的请求数（1–32）", "Limit concurrent upstream proxy requests");
                                        SpinBox { value <=> root.proxy-concurrency; minimum: 1; maximum: 32; width: 120px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("代理速率限制 (QPS)", "Proxy Rate Limit (QPS)");
                                        subtitle: root.tr("每秒允许通过的请求数（0.0 表示不限）", "Requests per second (0.0 = unlimited)");
                                        LineEdit { text <=> root.proxy-qps; width: 120px; placeholder-text: "3.0"; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("代理结果缓存", "Proxy Cache");
                                        subtitle: root.tr("相同页面段落直接从本地缓存返回，节省额度", "Cache proxy responses locally");
                                        FluentSwitch { checked <=> root.proxy-cache; }
                                        SpinBox { value <=> root.proxy-cache-size; minimum: 0; maximum: 50000; enabled: root.proxy-cache; width: 120px; }
                                        Button { text: root.tr("清空缓存", "Clear"); clicked => { root.action("clear"); } }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("代理自动注入术语表", "Inject Glossary in Proxy");
                                        subtitle: root.tr("为经过本地代理的翻译请求自动附加启用的术语", "Apply enabled glossaries to proxy calls");
                                        FluentSwitch { checked <=> root.proxy-glossary; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("代理自动降级", "Proxy Auto Fallback");
                                        subtitle: root.tr("遇到 429 限流或超时自动冷却 30 秒并切换模型", "Cooldown 30s on 429 and switch model");
                                        FluentSwitch { checked <=> root.proxy-fallback; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("允许代理使用备用端点", "Allow Backup Endpoint in Proxy");
                                        subtitle: root.tr("内置模型全部不可用时回退到下方 OpenAI 兼容接口", "Fallback to custom OpenAI endpoint");
                                        FluentSwitch { checked <=> root.use-backup; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("备用接口地址 (OpenAI 兼容)", "Backup API Base");
                                        subtitle: root.tr("支持 Ollama / 硅基流动 / DeepSeek 等兼容接口", "e.g. http://127.0.0.1:11434/v1");
                                        LineEdit { text <=> root.endpoint; placeholder-text: "https://…/v1"; width: 320px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("备用模型名称", "Backup Model");
                                        subtitle: root.tr("调用备用端点或翻译页选「备用模型」时使用", "Model ID sent to backup endpoint");
                                        LineEdit { text <=> root.custom; placeholder-text: "qwen2.5:7b / deepseek-chat"; width: 240px; }
                                    }
                                    Divider {}
                                    SettingRow {
                                        title: root.tr("备用 API 密钥", "Backup API Key");
                                        subtitle: root.tr("经 Windows DPAPI 加密保存在本机，本地 Ollama 可留空", "Encrypted with DPAPI; optional for Ollama");
                                        LineEdit { text <=> root.secret; input-type: InputType.password; placeholder-text: "API key"; width: 220px; }
                                        Button { text: root.tr("测试备用模型", "Test"); enabled: !root.busy; clicked => { root.action("probe"); } }
                                    }
                                }
                            }
                        }
                    }
                    if root.page == 4 : HorizontalLayout {
                        spacing: 8px;
                        Button { text: root.tr("保存设置", "Save settings"); primary: true; clicked => { root.action("save"); } }
                        Button { text: root.tr("打开日志", "Logs"); clicked => { root.action("logs"); } }
                        Rectangle { horizontal-stretch: 1; }
                        Text { text: "IndexTranslate 3.0 · #MadeWithSlint"; font-size: 11px; color: Theme.muted; vertical-alignment: center; }
                    }

                    // Bottom status bar (shown on non-translate pages; translate page has its own card footer with StatusDot)
                    if root.page != 0 : HorizontalLayout {
                        height: 22px;
                        spacing: 8px;
                        Rectangle { width: 8px; height: 16px; StatusDot { y: 4px; kind: root.status-kind; } }
                        Text { text: root.status; font-size: 12px; color: Theme.muted; overflow: elide; vertical-alignment: center; }
                    }
                }
            }
        }
    }
}
