//! Win32 ownership is confined to this module.
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
    System::Threading::CreateMutexW,
    UI::{
        Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_F9,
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
    pub fn register() -> io::Result<Self> {
        Self::bind(VK_F9)
    }
    pub fn bind(key: u16) -> io::Result<Self> {
        // SAFETY: a null HWND registers on this thread. The guard is !Send.
        if unsafe {
            RegisterHotKey(
                null_mut(),
                key.into(),
                MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                key as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(key.into(), std::marker::PhantomData))
    }
    pub fn pressed() -> Option<u16> {
        let mut msg = MSG::default();
        // SAFETY: only the owning thread consumes the registered hotkey messages.
        unsafe {
            (PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0)
                .then_some(msg.wParam as u16)
        }
    }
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
