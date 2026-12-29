//! Win32 ownership is confined to this module.
use std::{
    io,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{Mutex, OnceLock, mpsc},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, LocalFree,
        WPARAM,
    },
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
    System::Threading::CreateMutexW,
    UI::{
        Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
            UnregisterHotKey,
        },
        WindowsAndMessaging::{MSG, PM_REMOVE, PeekMessageW, WM_HOTKEY},
    },
};

pub struct Instance(HANDLE);
impl Instance {
    pub fn acquire(name: &str) -> io::Result<Self> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: name is terminated, and the returned handle is owned by Instance.
        unsafe {
            let handle = CreateMutexW(null(), 0, name.as_ptr());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let guard = Self(handle);
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "IndexTranslate 正在运行",
                ));
            }
            Ok(guard)
        }
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the live mutex handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub struct Hotkey(i32, std::marker::PhantomData<*mut ()>);
impl Hotkey {
    #[cfg(test)]
    pub fn bind(key: u16) -> io::Result<Self> {
        Self::bind_custom(key.into(), MOD_ALT | MOD_CONTROL, key as u32)
    }
    pub fn bind_custom(id: i32, modifiers: u32, vk: u32) -> io::Result<Self> {
        // SAFETY: a null HWND registers on this thread. The guard is !Send.
        if unsafe { RegisterHotKey(null_mut(), id, modifiers | MOD_NOREPEAT, vk) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(id, std::marker::PhantomData))
    }
    pub fn pressed() -> Option<i32> {
        let mut msg = MSG::default();
        // SAFETY: only the owning thread consumes the registered hotkey messages.
        unsafe {
            (PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0)
                .then_some(msg.wParam as i32)
        }
    }
}

/// Parse a human-readable hotkey like `Ctrl+Alt+S` or `Ctrl+Shift+F7` into Win32 `(modifiers, vk, canonical)`.
pub fn parse_hotkey(spec: &str) -> Result<(u32, u32, String), String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("快捷键为空".into());
    }
    let mut mods = 0u32;
    let mut mod_labels = Vec::new();
    let mut key_vk: Option<(u32, String)> = None;
    for raw in trimmed.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let upper = raw.to_ascii_uppercase();
        match upper.as_str() {
            "CTRL" | "CONTROL" => {
                if mods & MOD_CONTROL == 0 {
                    mods |= MOD_CONTROL;
                    mod_labels.push("Ctrl");
                }
            }
            "ALT" => {
                if mods & MOD_ALT == 0 {
                    mods |= MOD_ALT;
                    mod_labels.push("Alt");
                }
            }
            "SHIFT" => {
                if mods & MOD_SHIFT == 0 {
                    mods |= MOD_SHIFT;
                    mod_labels.push("Shift");
                }
            }
            "WIN" | "SUPER" | "META" => {
                if mods & MOD_WIN == 0 {
                    mods |= MOD_WIN;
                    mod_labels.push("Win");
                }
            }
            _ => {
                if key_vk.is_some() {
                    return Err(format!("包含多个主键: {spec}"));
                }
                let parsed = if upper.len() == 1 {
                    let b = upper.as_bytes()[0];
                    if b.is_ascii_uppercase() || b.is_ascii_digit() {
                        Some((b as u32, upper.clone()))
                    } else {
                        None
                    }
                } else if let Some(num) =
                    upper.strip_prefix('F').and_then(|s| s.parse::<u32>().ok())
                    && (1..=24).contains(&num)
                {
                    Some((0x6F + num, format!("F{num}")))
                } else {
                    match upper.as_str() {
                        "SPACE" => Some((0x20, "Space".into())),
                        "TAB" => Some((0x09, "Tab".into())),
                        "INSERT" | "INS" => Some((0x2D, "Insert".into())),
                        "DELETE" | "DEL" => Some((0x2E, "Delete".into())),
                        "HOME" => Some((0x24, "Home".into())),
                        "END" => Some((0x23, "End".into())),
                        "PAGEUP" | "PGUP" => Some((0x21, "PageUp".into())),
                        "PAGEDOWN" | "PGDN" => Some((0x22, "PageDown".into())),
                        "UP" => Some((0x26, "Up".into())),
                        "DOWN" => Some((0x28, "Down".into())),
                        "LEFT" => Some((0x25, "Left".into())),
                        "RIGHT" => Some((0x27, "Right".into())),
                        _ => None,
                    }
                };
                let Some(vk) = parsed else {
                    return Err(format!("不支持的按键: {raw}"));
                };
                key_vk = Some(vk);
            }
        }
    }
    let Some((vk, key_label)) = key_vk else {
        return Err("缺少主键（例如 Ctrl+Alt+T）".into());
    };
    if mods == 0 {
        return Err("全局快捷键至少需要一个修饰键（Ctrl/Alt/Shift/Win）".into());
    }
    mod_labels.push(&key_label);
    Ok((mods, vk, mod_labels.join("+")))
}
impl Drop for Hotkey {
    fn drop(&mut self) {
        // SAFETY: guard lives on the thread that registered this ID.
        unsafe {
            UnregisterHotKey(null_mut(), self.0);
        }
    }
}

pub fn protect(data: &[u8], decrypt: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(io::Error::other)?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads input during this call and returns a LocalAlloc buffer.
    unsafe {
        let ok = if decrypt {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let bytes = if out.cbData == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec()
        };
        LocalFree(out.pbData.cast());
        Ok(bytes)
    }
}

#[test]
fn win32_round_trip() -> io::Result<()> {
    let _one = Instance::acquire("Local\\IndexTranslateTest")?;
    assert!(Instance::acquire("Local\\IndexTranslateTest").is_err());
    for key in 0x75..=0x78 {
        drop(Hotkey::bind(key)?);
        drop(Hotkey::bind(key)?);
    }
    let data = b"test-only";
    let encrypted = protect(data, false)?;
    assert_ne!(encrypted, data);
    assert_eq!(protect(&encrypted, true)?, data);
    Ok(())
}

use windows_sys::Win32::{
    System::{Registry::*, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows_sys::core::w;
pub fn startup(enabled: bool) -> io::Result<()> {
    let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = w!("IndexTranslateRustPreview");
    let cmd: Vec<_> = format!("\"{}\"", std::env::current_exe()?.display())
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: all strings are NUL terminated and data lives through the call.
    let code = unsafe {
        if enabled {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                path,
                name,
                REG_SZ,
                cmd.as_ptr().cast(),
                (cmd.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, path, name)
        }
    };
    if code == 0 || (!enabled && code == 2) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

pub fn signal(raise: bool) -> io::Result<Instance> {
    // SAFETY: this named event is owned by the Instance guard.
    unsafe {
        let h = CreateEventW(null(), 0, 0, w!("Local\\IndexTranslateRustShow"));
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let guard = Instance(h);
        if raise && SetEvent(h) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(guard)
    }
}
impl Instance {
    pub fn raised(&self) -> bool {
        // SAFETY: the handle remains open for this nonblocking wait.
        unsafe { WaitForSingleObject(self.0, 0) == 0 }
    }
}

pub fn selection() -> Result<(usize, String), String> {
    use windows::Win32::{System::Com::*, UI::Accessibility::*};
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: strictly paired with CoInitializeEx on the same worker thread.
            unsafe { CoUninitialize() }
        }
    }
    let read = || -> windows::core::Result<_> {
        // SAFETY: interfaces remain on this COM apartment and drop before the guard.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let _guard = Com;
            let hwnd = GetForegroundWindow();
            let api: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let element = api.GetFocusedElement()?;
            if hwnd.is_null() || element.CurrentIsPassword()?.as_bool() {
                return Ok(None);
            }
            let pattern: IUIAutomationTextPattern =
                element.GetCurrentPatternAs(UIA_TextPatternId)?;
            let ranges = pattern.GetSelection()?;
            if ranges.Length()? != 1 {
                return Ok(None);
            }
            let text = ranges.GetElement(0)?.GetText(96001)?.to_string();
            Ok((!text.trim().is_empty() && GetForegroundWindow() == hwnd)
                .then_some((hwnd as usize, text)))
        }
    };
    read()
        .map_err(|e| format!("无法读取选区 · {e}"))?
        .ok_or("请选择可读取的文字".into())
}

pub fn replace(hwnd: usize, source: &str, text: &str) -> Result<(), String> {
    let (now, selected) = selection()?;
    if hwnd != now || source != selected || text.is_empty() {
        return Err("选区已改变，已取消替换".into());
    }
    let mut keys = Vec::new();
    for code in text.encode_utf16() {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            keys.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wScan: code,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            });
        }
    }
    // SAFETY: input is a contiguous live slice, foreground is checked immediately before injection.
    unsafe {
        if GetForegroundWindow() as usize != hwnd
            || SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32)
                != keys.len() as u32
        {
            return Err("无法写入目标窗口".into());
        }
    }
    Ok(())
}

pub fn supervise(child: &std::process::Child) -> io::Result<Instance> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    // SAFETY: the job guard owns the only job handle, child handle is borrowed for assignment.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let guard = Instance(job);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(job, child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(guard)
    }
}
#[test]
fn show_signal_and_child_cleanup() -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    let event = signal(false)?;
    let _sender = signal(true)?;
    assert!(event.raised());
    assert!(!event.raised());
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .args(["--ignored", "--exact", "platform::wait_for_parent"])
        .creation_flags(0x08000000)
        .spawn()?;
    let job = supervise(&child)?;
    std::thread::sleep(std::time::Duration::from_millis(120));
    assert!(child.try_wait()?.is_none());
    let before = std::time::Instant::now();
    drop(job);
    child.wait()?;
    assert!(before.elapsed() < std::time::Duration::from_secs(2));
    Ok(())
}
#[test]
#[ignore = "helper child used by show_signal_and_child_cleanup"]
fn wait_for_parent() {
    std::thread::sleep(std::time::Duration::from_secs(3))
}
pub fn clipboard_sequence() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}
pub fn foreground_name() -> String {
    use windows_sys::Win32::{
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    };
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid == 0 {
            return String::new();
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..size as usize])
            .rsplit('\\')
            .next()
            .unwrap_or_default()
            .to_string()
    }
}

struct DropState {
    orig_proc: isize,
    tx: mpsc::Sender<Vec<PathBuf>>,
}

static DROP_STATE: OnceLock<Mutex<Option<DropState>>> = OnceLock::new();

unsafe extern "system" fn drop_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::{
        Shell::{DragFinish, DragQueryFileW, HDROP},
        WindowsAndMessaging::{CallWindowProcW, WM_DROPFILES},
    };
    if msg == WM_DROPFILES {
        let hdrop = wparam as HDROP;
        let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, null_mut(), 0) };
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = unsafe { DragQueryFileW(hdrop, i, null_mut(), 0) };
            if len > 0 {
                let mut buf = vec![0u16; len as usize + 1];
                let copied = unsafe { DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1) };
                if copied > 0 {
                    paths.push(PathBuf::from(String::from_utf16_lossy(
                        &buf[..copied as usize],
                    )));
                }
            }
        }
        unsafe { DragFinish(hdrop) };
        if !paths.is_empty()
            && let Some(cell) = DROP_STATE.get()
            && let Ok(guard) = cell.lock()
            && let Some(state) = guard.as_ref()
        {
            let _ = state.tx.send(paths);
        }
        return 0;
    }
    let orig = DROP_STATE
        .get()
        .and_then(|c| c.lock().ok())
        .and_then(|g| g.as_ref().map(|s| s.orig_proc))
        .unwrap_or(0);
    if orig != 0 {
        let proc: WNDPROC = unsafe { std::mem::transmute(orig) };
        unsafe { CallWindowProcW(proc, hwnd, msg, wparam, lparam) }
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

/// Attach Win32 `WM_DROPFILES` to the main IndexTranslate window so users can drag files/folders in.
pub fn install_file_drop(tx: mpsc::Sender<Vec<PathBuf>>) -> bool {
    use windows_sys::Win32::UI::Shell::DragAcceptFiles;
    struct Search {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        let search = unsafe { &mut *(lparam as *mut Search) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == search.pid && unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut title = [0u16; 128];
            let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
            if len > 0
                && String::from_utf16_lossy(&title[..len as usize]).contains("IndexTranslate")
            {
                search.found = hwnd;
                return 0;
            }
        }
        1
    }
    let mut search = Search {
        pid: std::process::id(),
        found: null_mut(),
    };
    unsafe { EnumWindows(Some(enum_cb), (&mut search as *mut Search) as LPARAM) };
    if search.found.is_null() {
        return false;
    }
    let cell = DROP_STATE.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap();
    if guard.is_some() {
        return true;
    }
    unsafe { DragAcceptFiles(search.found, 1) };
    let prev = unsafe {
        SetWindowLongPtrW(
            search.found,
            GWLP_WNDPROC,
            drop_wndproc as *const () as usize as isize,
        )
    };
    if prev == 0 {
        return false;
    }
    *guard = Some(DropState {
        orig_proc: prev,
        tx,
    });
    true
}

struct ClipboardGuard;
impl ClipboardGuard {
    fn open() -> Result<Self, String> {
        use windows_sys::Win32::System::DataExchange::OpenClipboard;
        for _ in 0..5 {
            // SAFETY: null HWND opens clipboard for the current task; Drop always closes it.
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Ok(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("剪贴板被其他程序占用，请稍后重试".into())
    }
}
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: paired with OpenClipboard in ClipboardGuard::open.
        unsafe { windows_sys::Win32::System::DataExchange::CloseClipboard() };
    }
}

/// Read UTF-16 text synchronously from the Windows clipboard without blocking WinRT STA async.
pub fn clipboard_text() -> Result<String, String> {
    use windows_sys::Win32::System::{
        DataExchange::{GetClipboardData, IsClipboardFormatAvailable},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    };
    const CF_UNICODETEXT: u32 = 13;
    for attempt in 0..3 {
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                return Err("剪贴板中没有文本".into());
            }
            let _guard = ClipboardGuard::open()?;
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                if attempt < 2 {
                    drop(_guard);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    continue;
                }
                return Err(format!(
                    "无法读取剪贴板文本 ({})",
                    io::Error::last_os_error()
                ));
            }
            let max_bytes = GlobalSize(handle);
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                return Err("无法锁定剪贴板内存".into());
            }
            let max_u16 = (max_bytes / 2).min(4 * 1024 * 1024);
            let slice = std::slice::from_raw_parts(ptr, max_u16);
            let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let text = String::from_utf16_lossy(&slice[..len]);
            GlobalUnlock(handle);
            return Ok(text);
        }
    }
    Err("无法读取剪贴板文本".into())
}

/// Write UTF-16 text synchronously to the Windows clipboard via Win32 CF_UNICODETEXT.
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{EmptyClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
    };
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let bytes = wide.len() * 2;
    unsafe {
        let _guard = ClipboardGuard::open()?;
        if EmptyClipboard() == 0 {
            return Err("无法清空剪贴板".into());
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            return Err("剪贴板内存分配失败".into());
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            return Err("无法锁定剪贴板内存".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            return Err("写入剪贴板失败".into());
        }
        Ok(())
    }
}

const CF_DIB: u32 = 8;
fn png_format() -> u32 {
    static PNG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PNG.get_or_init(|| unsafe {
        windows_sys::Win32::System::DataExchange::RegisterClipboardFormatA(c"PNG".as_ptr().cast())
    })
}

pub fn has_image() -> bool {
    use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
    unsafe {
        IsClipboardFormatAvailable(CF_DIB) != 0 || IsClipboardFormatAvailable(png_format()) != 0
    }
}

pub fn clipboard_image() -> Option<Vec<u8>> {
    let _guard = ClipboardGuard::open().ok()?;
    read_image_format(png_format()).or_else(|| read_image_format(CF_DIB))
}

fn read_image_format(format: u32) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::{
        DataExchange::{GetClipboardData, IsClipboardFormatAvailable},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    };
    unsafe {
        if format == 0 || IsClipboardFormatAvailable(format) == 0 {
            return None;
        }
        let handle = GetClipboardData(format);
        if handle.is_null() {
            return None;
        }
        let size = GlobalSize(handle);
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return None;
        }
        let bmp = if format != CF_DIB && (8..=64 * 1024 * 1024).contains(&size) {
            let bytes = std::slice::from_raw_parts(ptr as *const u8, size);
            bytes
                .starts_with(b"\x89PNG\r\n\x1a\n")
                .then(|| bytes.to_vec())
        } else if format == CF_DIB && (40..=64 * 1024 * 1024).contains(&size) {
            let slice = std::slice::from_raw_parts(ptr as *const u8, size);
            let header_size = u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
            let bpp = u16::from_le_bytes([slice[14], slice[15]]);
            // BITMAPINFOHEADER stores BI_BITFIELDS masks outside the 40-byte header.
            let masks = if header_size == 40 && slice[16..20] == 3u32.to_le_bytes() {
                12
            } else {
                0
            };
            let colors_used = u32::from_le_bytes([slice[32], slice[33], slice[34], slice[35]]);
            let palette = if colors_used > 0 {
                colors_used.saturating_mul(4)
            } else if bpp <= 8 {
                (1u32 << bpp).saturating_mul(4)
            } else {
                0
            };
            14u32
                .checked_add(header_size)
                .and_then(|v| v.checked_add(masks))
                .and_then(|v| v.checked_add(palette))
                .and_then(|offset| {
                    let total = 14u32.checked_add(size as u32)?;
                    let mut out = Vec::with_capacity(total as usize);
                    out.extend_from_slice(b"BM");
                    out.extend_from_slice(&total.to_le_bytes());
                    out.extend_from_slice(&0u32.to_le_bytes());
                    out.extend_from_slice(&offset.to_le_bytes());
                    out.extend_from_slice(slice);
                    Some(out)
                })
        } else {
            None
        };
        GlobalUnlock(handle);
        bmp
    }
}

#[test]
fn parse_hotkey_variants() {
    let (m, vk, label) = parse_hotkey("ctrl + alt + s").unwrap();
    assert_eq!(m, MOD_CONTROL | MOD_ALT);
    assert_eq!(vk, b'S' as u32);
    assert_eq!(label, "Ctrl+Alt+S");

    let (m2, vk2, label2) = parse_hotkey("Shift+Ctrl+F7").unwrap();
    assert_eq!(m2, MOD_SHIFT | MOD_CONTROL);
    assert_eq!(vk2, 0x76);
    assert_eq!(label2, "Shift+Ctrl+F7");

    assert!(parse_hotkey("").is_err());
    assert!(parse_hotkey("F7").is_err());
    assert!(parse_hotkey("Ctrl+Alt").is_err());
    assert!(parse_hotkey("Ctrl+UnknownKey").is_err());
}

#[test]
#[ignore = "writes to the interactive Windows clipboard"]
fn clipboard_win32_round_trip() {
    let previous = clipboard_text().ok();
    let sample = "IndexTranslate 测试 123";
    set_clipboard_text(sample).unwrap();
    assert_eq!(clipboard_text().unwrap(), sample);
    if let Some(prev) = previous {
        let _ = set_clipboard_text(&prev);
    }
}
