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

pub struct Hotkey(std::marker::PhantomData<*mut ()>);
impl Hotkey {
    pub fn register() -> io::Result<Self> {
        // SAFETY: a null HWND registers on this thread. The guard is !Send.
        if unsafe {
            RegisterHotKey(
                null_mut(),
                0x3c1,
                MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                VK_F9 as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(std::marker::PhantomData))
    }
    pub fn pressed(&self) -> bool {
        let mut msg = MSG::default();
        // SAFETY: only the owning thread consumes the registered hotkey messages.
        unsafe {
            PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0
                && msg.wParam == 0x3c1
        }
    }
}
impl Drop for Hotkey {
    fn drop(&mut self) {
        // SAFETY: guard lives on the thread that registered this ID.
        unsafe {
            UnregisterHotKey(null_mut(), 0x3c1);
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
    drop(Hotkey::register()?);
    drop(Hotkey::register()?);
    let data = b"test-only";
    let encrypted = protect(data, false)?;
    assert_ne!(encrypted, data);
    assert_eq!(protect(&encrypted, true)?, data);
    Ok(())
}
