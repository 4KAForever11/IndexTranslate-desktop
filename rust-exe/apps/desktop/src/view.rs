slint::slint! {
    #[edition="1.19"]
    import { Button, LineEdit, TextEdit, ComboBox, SpinBox, CheckBox, ListView, Palette } from "std-widgets.slint";

    export component Tray inherits SystemTrayIcon {
        icon: @image-url("../../../../assets/icon.png");
        tooltip: "IndexTranslate";
        callback restore();
        callback exit-app();
        Menu {
            MenuItem { title: "IndexTranslate"; activated => { root.restore(); } }
            MenuItem { title: "退出 / Exit"; activated => { root.exit-app(); } }
        }
    }

    export component FloatView inherits Window {
        title:"IndexTranslate";
        always-on-top:true;
        preferred-width:420px; preferred-height:165px;
        in property <string> result;
        VerticalLayout {padding:10px; TextEdit {read-only:true;wrap:word-wrap;text:root.result;} }
    }
    export component Desktop inherits Window {
        title: "IndexTranslate · Rust";
        icon: @image-url("../../../../assets/icon.png");
        min-width: 1020px; min-height: 550px;
        preferred-width: 1180px; preferred-height: 710px;
        in-out property <bool> english;
        in-out property <[string]> style-names;
        in-out property <[string]> style-ids;
        in-out property <[string]> style-prompts;
        in-out property <int> style-index;
        out property <string> style-id:root.style-ids[root.style-index];
        out property <string> style-prompt:root.style-prompts[root.style-index];
        in-out property <string> segment;
        in-out property <bool> comparison;
        in-out property <bool> pdf-mode;
        in-out property <bool> monitoring;
        in-out property <bool> record-source;
        in-out property <bool> plural;
        in-out property <bool> past;
        in-out property <bool> streaming;
        in-out property <bool> glossary-on;
        in-out property <image> picture;
        in-out property <bool> attached;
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
        callback maintain(string);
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
        in-out property <bool> dark;
        in-out property <int> page;
        in-out property <int> model;
        in-out property <int> src;
        in-out property <int> dst;
        in property <[string]> languages;
        in-out property <string> original;
        in-out property <string> translated;
        in-out property <string> instruction;
        in-out property <string> endpoint;
        in-out property <string> custom;
        in-out property <string> secret;
        in-out property <int> port: 8080;
        in-out property <int> delay: 5;
        in-out property <int> parallel: 1;
        in-out property <bool> cache: true;
        in-out property <bool> fallback: true;
        in-out property <bool> auto-start: true;
        in-out property <bool> use-backup;
        in-out property <bool> dual: true;
        in-out property <bool> busy;
        in-out property <int> busy-page: -1;
        in-out property <int> list-generation: 0;
        in-out property <bool> online;
        in-out property <string> stats;
        in-out property <string> status;
        in-out property <string> keyword;
        in-out property <int> history-page;
        in property <int> history-count;
        in-out property <string> term;
        in-out property <string> meaning;
        in-out property <string> group-name: "默认";
        in-out property <string> job-id;
        in-out property <string> job-title;
        in-out property <string> review;
        in property <image> preview;
        in-out property <int> selected: -1;
        in-out property <[string]> rows;
        in property <[string]> jobs;
        callback action(string);
        callback choose(int);
        callback select-job(int);
        changed dark => { Palette.color-scheme = self.dark ? ColorScheme.dark : ColorScheme.light; }
        pure function tr(a:string,b:string)->string { return root.english ? b : a; }
        in-out property <bool> pin;
        always-on-top:root.pin;
        background:root.dark?#202124:#f5f6f8;
        function navigate(i:int) {
            root.pdf-mode=i==7;
            root.page=i==7?3:i;
            root.comparison=i==7;
            root.job-id="";
            root.rows=[]; root.review="";root.segment="";
            root.selected=-1;root.keyword="";root.history-page=0;
            root.action("refresh");
        }
        HorizontalLayout {
        Rectangle {
            width:154px;
            background:root.dark?#292b2e:#eff3f8;
            VerticalLayout {
                padding:8px;spacing:4px;
                HorizontalLayout {
                    height:44px;spacing:6px;
                    Image {width:22px;source:root.icon;image-fit:contain;}
                    Text {text:"IndexTranslate";font-size:14px;font-weight:600;vertical-alignment:center;}
                }
                for label[i] in [root.tr("翻译","Translate"),root.tr("历史","History"),root.tr("术语表","Glossary"),root.tr("批量","Batch"),root.tr("PDF 长文","PDF"),root.tr("扩展","Extensions")] : Rectangle {
                    property <int> target: i==4?7:i;
                    property <bool> active:root.pdf-mode?i==4:root.page==self.target;
                    height:38px;border-radius:5px;
                    background:self.active?(root.dark?#414449:#dfe7f0):touch.has-hover?#88888822:transparent;
                    if self.active:Rectangle { x:1px;width:3px;height:18px;background:#0084db;border-radius:1px;}
                    Text {x:15px;text:label;vertical-alignment:center;font-size:14px;}
                    touch:=TouchArea { clicked=>{root.navigate(parent.target);} }
                }
                Rectangle {vertical-stretch:1;}
                Button {text:root.tr("设置","Settings");primary:root.page==4;clicked=>{root.navigate(4);}}
                Button {text:root.tr("关于与同步","About & Sync");primary:root.page==6;clicked=>{root.navigate(6);}}
                CheckBox {text:root.tr("深色模式","Dark");checked <=> root.dark;}
            }
        }
        VerticalLayout {
            padding:16px;spacing:12px;
            if root.page==6 : VerticalLayout {
                spacing:12px;
                HorizontalLayout {
                    Button {text:root.tr("数据目录","Data folder");clicked=>{root.action("data-dir");}}
                    Button {text:"GitHub";clicked=>{root.action("project");}}
                    Button {text:root.tr("发行版","Releases");clicked=>{root.action("releases");}}
                }
                Text { text: "WebDAV"; font-size:18px; font-weight:600; }
                LineEdit { text <=> root.dav; placeholder-text:root.tr("已有目录地址 https://…","Existing directory https://…"); }
                HorizontalLayout {
                    LineEdit { text <=> root.user; placeholder-text:root.tr("用户名","Username"); }
                    LineEdit { text <=> root.password; input-type:InputType.password; placeholder-text:root.tr("应用密码","App password"); }
                    Button { text:root.tr("保存连接","Save"); enabled:!root.syncing;clicked=>{root.maintain("save-dav");} }
                }
                HorizontalLayout {
                    Button { text:root.tr("预览同步","Preview sync");enabled:!root.syncing && root.dav!="";clicked=>{root.maintain("preview");} }
                    Button { text:root.tr("恢复预览","Preview backup");enabled:!root.syncing;clicked=>{root.maintain("recover-preview");} }
                    if root.pending!=0:Button { primary:true;text:root.pending==1?root.tr("确认同步","Sync now"):root.tr("确认恢复","Restore");enabled:!root.syncing&&!root.busy;clicked=>{root.maintain(root.pending==1?"sync":"recover");} }
                }
                TextEdit { read-only:true; wrap:word-wrap; text:root.report; }
                Text { text: "IndexTranslate  "+root.version; font-size:18px; font-weight:600; }
                HorizontalLayout {
                    CheckBox { text:root.tr("启动后自动检查","Check on startup");checked <=> root.auto-update;toggled=>{root.maintain("auto");} }
                    Button { text:root.tr("检查更新","Check updates");enabled:!root.checking;clicked=>{root.maintain("check");} }
                    if root.available:Button { primary:true; text:root.tr("下载并重启","Install & restart");enabled:!root.checking&&!root.busy&&!root.syncing&&!root.recording;clicked=>{root.maintain("upgrade");} }
                }
                Text { text:root.update-info; wrap:word-wrap; }
            }
            if root.page==5 : VerticalLayout {
                HorizontalLayout {spacing:8px;
                    CheckBox {checked <=> root.floating;text:root.tr("悬浮译文","Floating result");}
                    Button {text:root.tr("剪贴板翻译","Clipboard");enabled:!root.busy;clicked=>{root.action("clipboard");}}
                    Text {text:root.tr("划词 Ctrl+Alt+F7    原位替换 Ctrl+Alt+F8","Selection Ctrl+Alt+F7    Replace Ctrl+Alt+F8");vertical-alignment:center;}
                }
                spacing:16px;
                Text {text:root.tr("扩展中心","Extensions"); font-size:22px; font-weight:700; }
                HorizontalLayout { Text { text:"PDF · lopdf"; vertical-alignment:center; } Button {text:root.tr("打开 PDF","Open PDF");enabled:!root.busy;clicked=>{root.action("pdf");}} }
                HorizontalLayout { Text { text:"OCR · Windows"; vertical-alignment:center; } Button {text:root.tr("框选翻译 Ctrl+Alt+F6","Snip Ctrl+Alt+F6");enabled:!root.busy;clicked=>{root.action("select");}} Button {text:root.tr("识别图片","Recognize image");enabled:!root.busy;clicked=>{root.action("ocr");}} }
                HorizontalLayout { Text { text:"ASR · Whisper"; vertical-alignment:center; } Button {text:root.tr("安装 36 MB","Install 36 MB");enabled:!root.busy;clicked=>{root.action("install");}} Button {text:root.tr("转写 WAV","Transcribe WAV");enabled:!root.busy;clicked=>{root.action("asr");}} Button {text:root.tr("扩展目录","Extensions folder");clicked=>{root.action("folder");}} }
                HorizontalLayout { spacing:12px;
                    Button {primary:root.recording;text:root.recording?root.tr("停止系统字幕","Stop captions"):root.tr("系统音频字幕","System captions");clicked=>{root.action("captions");}}
                    CheckBox {checked <=> root.bilingual; enabled:!root.recording;text:root.tr("发送字幕给翻译模型","Send captions to translation model");}
                }
                TextEdit {text:root.caption;read-only:true;wrap:word-wrap;}
            }
            if root.page==0 || root.page==3 : HorizontalLayout {
                spacing: 8px;
                ComboBox { model: root.languages; current-index <=> root.src; }
                Button { text:root.tr("交换","Swap");enabled:root.src>0 && !root.busy;clicked=>{root.action("swap");} }
                ComboBox { model: root.languages; current-index <=> root.dst; }
                Rectangle { horizontal-stretch: 1; }
                if root.page==3 && root.pdf-mode:Text {text:"Index-Nailong-9B";vertical-alignment:center;}
                if root.page!=3 || !root.pdf-mode:ComboBox { model: ["Index-Translate-35B-A3B","Index-Translate-9B","Index-Translate-2B","Index-Nailong-9B",root.custom==""? root.tr("备用模型","Custom"):root.custom]; current-index <=> root.model; }
            }
            if root.page==0 : VerticalLayout {
                spacing: 8px;
                HorizontalLayout {
                    ComboBox { model:root.style-names;current-index <=> root.style-index; width:160px; }
                    LineEdit { text <=> root.instruction; placeholder-text:root.tr("可选翻译指令","Optional instructions"); }
                }
                HorizontalLayout {
                    spacing: 12px;
                    VerticalLayout {
                        HorizontalLayout {
                            Text { text:root.tr("原文","Source")+"    Ctrl+Enter"; font-weight:600;vertical-alignment:center; }
                            Button { text:root.tr("截图","Snip");enabled:!root.busy;clicked=>{root.action("select");} }
                            Button { text:root.tr("粘贴","Paste");enabled:!root.busy;clicked=>{root.action("paste");} }
                        }
                        if root.attached:Image {source:root.picture; height:130px; image-fit:contain;}
                        FocusScope {
                            vertical-stretch:1;horizontal-stretch:1;
                            key-pressed(e)=>{if e.text==Key.Return && e.modifiers.control {if !root.busy {root.action("translate");} return accept;} return reject;}
                            TextEdit { width:100%;height:100%;text <=> root.original; wrap: word-wrap; }
                        }
                    }
                    VerticalLayout {
                        HorizontalLayout {
                            Text { text:root.tr("译文","Translation"); font-weight:600;vertical-alignment:center; }
                            Button {text:root.tr("复制","Copy");enabled:root.translated!="";clicked=>{root.action("copy");}}
                        }
                        TextEdit { text <=> root.translated; wrap:word-wrap; read-only:true; }
                    }
                }
                HorizontalLayout {
                    spacing: 8px;
                    Button { text:root.tr("翻译","Translate"); primary:true; enabled:!root.busy && (root.original!="" || root.attached) && (!root.attached || root.model!=3); clicked=>{root.action("translate");} }
                    Button { text:root.tr("停止","Stop"); enabled:root.busy-page==0; clicked=>{root.action("stop");} }
                    Button { text:root.tr("清空","Clear"); enabled:!root.busy; clicked=>{root.original=""; root.translated="";root.action("detach");} }
                    Rectangle { horizontal-stretch:1; }
                    CheckBox {text:root.tr("窗口置顶","Pin");checked <=> root.pin;}
                    CheckBox {text:root.tr("自动翻译剪贴板","Auto clipboard");checked <=> root.monitoring;}
                    Button {text:root.attached?root.tr("移除图片","Remove"):root.tr("添加图片","Image");enabled:!root.busy && (root.attached || root.model!=3);clicked=>{root.action(root.attached?"detach":"attach");}}
                    Text { text: root.original.character-count + (root.model==3?" / 96,000":" / 12,000"); vertical-alignment:center; }
                }
            }
            if root.page==1 || root.page==2 : HorizontalLayout {
                spacing: 8px;
                LineEdit { text <=> root.keyword; placeholder-text:root.tr("关键词","Search"); accepted=>{root.history-page=0;root.action("refresh");} }
                Button { text:root.tr("查询","Find"); clicked=>{root.history-page=0;root.action("refresh");} }
                Button { text:root.tr("删除","Delete"); enabled:root.selected>=0; clicked=>{root.action("delete");} }
            }
            if root.page==2 : HorizontalLayout {
                spacing: 8px;
                LineEdit { text <=> root.group-name; placeholder-text:root.tr("分组","Group"); }
                LineEdit { text <=> root.term; placeholder-text:root.tr("术语","Term"); }
                LineEdit { text <=> root.meaning; placeholder-text:root.tr("译法","Translation"); }
                Button { text:root.tr("保存","Save"); clicked=>{root.action("term");} }
            }
            if root.page==2 : HorizontalLayout {
                Button {text:root.tr("导入","Import");enabled:!root.busy;clicked=>{root.action("load-terms");}}
                Button {text:root.tr("导出","Export");enabled:!root.busy;clicked=>{root.action("save-terms");}}
                CheckBox { text:root.tr("复数","Plural"); checked <=> root.plural; }
                CheckBox { text:root.tr("过去式","Past tense"); checked <=> root.past; }
                Button { text:root.tr("启用分组","Enable group");clicked=>{root.action("enable");} }
                Button { text:root.tr("停用分组","Disable group");clicked=>{root.action("disable");} }
            }
            if root.page==3 : HorizontalLayout {
                spacing: 6px;
                Button { text:root.pdf-mode?root.tr("打开 PDF","Open PDF"):root.tr("导入","Import"); enabled:!root.busy; clicked=>{root.action(root.pdf-mode?"pdf-import":"import");} }
                Button { text:root.tr("开始 / 继续","Resume"); primary:true; enabled:!root.busy && root.job-id!=""; clicked=>{root.action("run");} }
                Button { text:root.tr("暂停","Pause"); enabled:root.busy-page==3; clicked=>{root.action("pause");} }
                Button { text:root.tr("停止","Stop"); enabled:root.busy-page==3; clicked=>{root.action("stop");} }
                Button { text:root.tr("重试失败","Retry"); enabled:!root.busy && root.job-id!=""; clicked=>{root.action("failed");} }
                Button { text:root.tr("重翻告警","Warnings"); enabled:!root.busy && root.job-id!=""; clicked=>{root.action("warn");} }
                CheckBox { text: root.tr("双语","Dual"); checked <=> root.dual; }
                Button { text:root.tr("导出","Export"); enabled:root.job-id!=""; clicked=>{root.action("export");} }
            }
            if root.page==3 && !root.pdf-mode : HorizontalLayout {
                Button {text:root.tr("删除任务","Delete job");enabled:!root.busy && root.job-id!="";clicked=>{root.action("delete");}}
                CheckBox { checked <=> root.comparison; text:root.tr("长文对照","Compare"); }
                Button {text:"PDF"; enabled:!root.busy; clicked=>{root.comparison=true;root.action("pdf-import");}}
                Button {text:root.tr("校对 JSON","Review JSON");enabled:root.job-id!=""&&!root.busy;clicked=>{root.action("json");}}
                Button {text:root.tr("校对 CSV","Review CSV");enabled:root.job-id!=""&&!root.busy;clicked=>{root.action("csv");}}
                Button {text:root.tr("回填","Apply file");enabled:root.job-id!=""&&!root.busy;clicked=>{root.action("review");}}
            }
            if root.page==3 && root.comparison:HorizontalLayout {
                spacing:10px;
                VerticalLayout {
                    Text { text:root.tr("原文","Source")+"   "+root.segment.character-count+(root.pdf-mode?" / 96,000":""); }
                    if root.selected>=0 && root.preview.width>0:Image {source:root.preview;image-fit:contain;height:120px;}
                    TextEdit {text:root.segment;wrap:word-wrap;read-only:true;}
                }
                VerticalLayout {
                    Text { text:root.tr("译文","Translation")+"   "+root.review.character-count; }
                    TextEdit {text <=> root.review;wrap:word-wrap;read-only:root.busy;}
                }
            }
            if root.page>0 && root.page<4 : HorizontalLayout {
                vertical-stretch:root.page==3 && root.comparison?0:1;
                preferred-height:root.page==3 && root.comparison?125px:320px;
                spacing: 10px;
                if root.page==3 : ListView {
                    width:210px;
                    for title[i] in root.jobs: Button {text:title; enabled:!root.busy; clicked=>{root.select-job(i);} }
                }
                ListView {
                    for value[i] in root.rows: Rectangle {
                        background:root.selected==i? #3498db44 :Palette.alternate-background;
                        height:58px;
                        Text {x:10px; width:parent.width - 20px; text:value; wrap:word-wrap; overflow:elide;vertical-alignment:center;}
                        TouchArea { clicked=>{root.selected=i;root.choose(i);} double-clicked=>{if root.page==3 {root.comparison=true;} if root.page==1 && !root.busy {root.action("restore");}} }
                    }
                }
            }
            if root.page==1 : HorizontalLayout {
                spacing:10px;
                Button {text:root.tr("复制译文","Copy");enabled:root.selected>=0;clicked=>{root.action("copy-history");}}
                Button {text:root.tr("清空历史","Clear history");clicked=>{root.action("purge");}}
                Button {text:root.tr("回填","Restore");enabled:root.selected>=0&&!root.busy; clicked=>{root.action("restore");}}
                Rectangle {horizontal-stretch:1;}
                Button {text:"‹";enabled:root.history-page>0;clicked=>{root.history-page -= 1;root.action("refresh");}}
                Text {text:(root.history-page+1)+" / "+max(1,ceil(root.history-count/30));vertical-alignment:center;}
                Button {text:"›";enabled:(root.history-page+1)*30<root.history-count;clicked=>{root.history-page += 1;root.action("refresh");}}
            }
            if root.page==3 : HorizontalLayout {
                spacing: 6px;
                if !root.comparison && root.selected>=0 && root.preview.width>0: Image {source:root.preview; width:120px;height:90px;image-fit:contain;}
                if !root.comparison: LineEdit {text <=> root.review; placeholder-text:root.tr("校对译文","Review translation");}
                Button {text:root.tr("保存","Save"); enabled:root.selected>=0&&!root.busy; clicked=>{root.action("edit");}}
                Button {text:root.tr("暂停分段","Hold"); enabled:root.selected>=0; clicked=>{root.action("hold");}}
                Button {text:root.tr("恢复","Resume"); enabled:root.selected>=0; clicked=>{root.action("resume");}}
                Button {text:root.tr("重试此条","Retry one"); enabled:root.selected>=0&&!root.busy; clicked=>{root.action("one");}}
            }
            if root.page==4 : VerticalLayout {
                HorizontalLayout {
                    CheckBox { text:root.tr("流式输出","Streaming");checked <=> root.streaming; }
                    CheckBox { text:root.tr("记录来源进程","Source process");checked <=> root.record-source; }
                    CheckBox { text:root.tr("使用术语表","Use glossary");checked <=> root.glossary-on; }
                }
                spacing: 10px;
                Text {text:root.tr("翻译与外观","Translation and appearance");font-weight:700;}
                HorizontalLayout {
                    spacing:16px;
                    CheckBox {checked <=> root.dark; text:root.tr("深色模式","Dark mode");}
                    CheckBox {checked <=> root.english; text:"English";}
                    CheckBox {checked <=> root.cache; text:root.tr("结果缓存","Cache");}
                    CheckBox {checked <=> root.fallback; text:root.tr("自动降级","Fallback");}
                    Rectangle {horizontal-stretch:1;}
                }
                HorizontalLayout {
                    spacing:12px;
                    Text {text:root.tr("首字等待 (秒)","First token (s)");vertical-alignment:center;}
                    SpinBox {minimum:0;maximum:600;value <=> root.delay;}
                    Text {text:root.tr("批量并发","Batch");vertical-alignment:center;}
                    SpinBox {minimum:1; maximum:3; value <=> root.parallel;}
                }
                Text {text:root.tr("备用端点","OpenAI compatible API");font-weight:700;}
                HorizontalLayout {
                    spacing:8px;
                    LineEdit {text <=> root.endpoint; placeholder-text:"https://…/v1";}
                    LineEdit {text <=> root.custom; placeholder-text:root.tr("模型名称","Model");}
                    LineEdit {text <=> root.secret; input-type:InputType.password; placeholder-text:"API key";}
                    Button {text:root.tr("测试连接","Test");enabled:!root.busy;clicked=>{root.action("probe");}}
                }
                Text {text:root.tr("本地代理","Local proxy");font-weight:700;}
                HorizontalLayout {
                    spacing:8px;
                    Text {text:"127.0.0.1";vertical-alignment:center;}
                    SpinBox {value <=> root.port;minimum:1;maximum:65535;enabled:!root.online;}
                    CheckBox {checked <=> root.auto-start; text:root.tr("自动启动","Auto start");}
                    CheckBox {checked <=> root.use-backup; text:root.tr("允许备用端点","Use backup");}
                    Button {text:root.online?root.tr("停止代理","Stop"):root.tr("启动代理","Start");clicked=>{root.action("proxy");}}
                    Button {text:root.tr("刷新统计","Stats");clicked=>{root.action("stats");}}
                    Button {text:root.tr("清空代理缓存","Clear cache");clicked=>{root.action("clear");}}
                }
                Text {text:root.stats;}
                Rectangle {vertical-stretch:1;}
                HorizontalLayout {
                    spacing:8px;
                    Button {text:root.tr("保存设置","Save settings");primary:true;clicked=>{root.action("save");}}
                    CheckBox {checked <=> root.startup; text:root.tr("开机自启","At login");}
                    CheckBox {checked <=> root.tray-hide; text:root.tr("关闭到托盘","To tray");}
                    Button {text:root.tr("打开日志","Logs");clicked=>{root.action("logs");}}
                    Rectangle {horizontal-stretch:1;}
                    Text {text:"IndexTranslate 3.0 · #MadeWithSlint";vertical-alignment:center;}
                }
            }
            Text { text:root.status; overflow:elide; height:24px; }
        }
        }
    }
}
