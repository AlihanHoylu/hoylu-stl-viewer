//! Adds or removes a folder in the user's PATH (`HKCU\Environment`), leaving
//! every other entry untouched. Used by the installer so `hoylu` works in a
//! new terminal; done here because NSIS truncates long strings.

use std::path::Path;

use anyhow::Result;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_EXPAND_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows_core::PCWSTR;

pub fn add(dir: &Path) -> Result<()> {
    update(dir, true)
}

pub fn remove(dir: &Path) -> Result<()> {
    update(dir, false)
}

fn update(dir: &Path, present: bool) -> Result<()> {
    let dir = dir.to_string_lossy().trim_end_matches('\\').to_owned();
    let mut entries: Vec<String> = read_path()?.split(';').filter(|e| !e.is_empty()).map(str::to_owned).collect();
    let same = |e: &String| e.trim_end_matches('\\').eq_ignore_ascii_case(&dir);
    if entries.iter().any(same) == present {
        return Ok(());
    }
    if present {
        entries.push(dir.clone());
    } else {
        entries.retain(|e| !same(e));
    }
    write_path(&entries.join(";"))?;
    broadcast();
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The raw value, with `%VARIABLES%` left unexpanded.
fn read_path() -> Result<String> {
    let (key, name) = (wide("Environment"), wide("Path"));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let get = |data: Option<*mut core::ffi::c_void>, len: &mut u32| unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), flags, None, data, Some(len))
    };
    let mut len = 0u32;
    let status = get(None, &mut len);
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(String::new());
    }
    status.ok()?;
    let mut buf = vec![0u16; (len as usize).div_ceil(2)];
    get(Some(buf.as_mut_ptr().cast()), &mut len).ok()?;
    let chars = (len as usize / 2).saturating_sub(1);
    Ok(String::from_utf16_lossy(&buf[..chars]))
}

fn write_path(value: &str) -> Result<()> {
    let (key_name, name, data) = (wide("Environment"), wide("Path"), wide(value));
    let mut key = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key_name.as_ptr()), None, KEY_SET_VALUE, &mut key) }.ok()?;
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
    let result = unsafe { RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_EXPAND_SZ, Some(bytes)) };
    let _ = unsafe { RegCloseKey(key) };
    result.ok()?;
    Ok(())
}

/// Tells Explorer the environment changed, so terminals opened from now on see it.
fn broadcast() {
    let env = wide("Environment");
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(env.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            5000,
            None,
        )
    };
}
