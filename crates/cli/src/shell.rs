//! Calls the registered `.stl` thumbnail handler through COM, the way the
//! shell does, so the installed DLL can be tested over SSH without a desktop.

use std::path::Path;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::Graphics::Gdi::{DIBSECTION, DeleteObject, GetObjectW, HBITMAP};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, STGM_READ, STGM_SHARE_DENY_WRITE,
};
use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Shell::PropertiesSystem::IInitializeWithStream;
use windows::Win32::UI::Shell::{IThumbnailProvider, SHCreateStreamOnFileEx, WTS_ALPHATYPE};
use windows_core::{GUID, HSTRING, Interface, PCWSTR};

/// Where Explorer looks up the thumbnail provider for `.stl` (HKCU and HKLM merged).
const SLOT: &str = r".stl\ShellEx\{e357fccd-a995-4576-b01f-234630154e96}";

pub fn thumbnail(path: &Path, size: u32) -> Result<raster::Image> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let clsid =
        registered_handler()?.context("Hiçbir .stl simge eklentisi kayıtlı değil (regsvr32 çalıştırıldı mı?)")?;
    println!("Kayıtlı .stl simge eklentisi: {clsid}");
    let guid = GUID::try_from(clsid.trim_matches(['{', '}']))?;

    let provider: IThumbnailProvider = unsafe { CoCreateInstance(&guid, None, CLSCTX_INPROC_SERVER) }?;
    let init: IInitializeWithStream = provider.cast()?;
    let stream = unsafe {
        SHCreateStreamOnFileEx(
            &HSTRING::from(path),
            (STGM_READ | STGM_SHARE_DENY_WRITE).0,
            FILE_ATTRIBUTE_NORMAL.0,
            false,
            None,
        )
    }?;
    unsafe { init.Initialize(&stream, STGM_READ.0) }?;

    let mut bitmap = HBITMAP::default();
    let mut alpha = WTS_ALPHATYPE::default();
    unsafe { provider.GetThumbnail(size, &mut bitmap, &mut alpha) }?;
    let image = read_bitmap(bitmap);
    let _ = unsafe { DeleteObject(bitmap.into()) };
    image
}

fn registered_handler() -> Result<Option<String>> {
    let key: Vec<u16> = SLOT.encode_utf16().chain([0]).collect();
    let mut buf = vec![0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            PCWSTR(key.as_ptr()),
            PCWSTR::null(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    status.ok()?;
    let chars = (len as usize / 2).saturating_sub(1);
    Ok(Some(String::from_utf16_lossy(&buf[..chars])))
}

/// Copies a 32-bit premultiplied DIB back into a straight-alpha RGBA image.
fn read_bitmap(bitmap: HBITMAP) -> Result<raster::Image> {
    let mut ds = DIBSECTION::default();
    let written = unsafe { GetObjectW(bitmap.into(), size_of::<DIBSECTION>() as i32, Some((&raw mut ds).cast())) };
    if written != size_of::<DIBSECTION>() as i32 || ds.dsBm.bmBits.is_null() || ds.dsBm.bmBitsPixel != 32 {
        bail!("Eklenti 32 bit bir DIB döndürmedi");
    }
    let width = ds.dsBm.bmWidth as usize;
    let height = ds.dsBm.bmHeight.unsigned_abs() as usize;
    let stride = ds.dsBm.bmWidthBytes as usize;
    let top_down = ds.dsBmih.biHeight < 0;
    let bits = unsafe { std::slice::from_raw_parts(ds.dsBm.bmBits as *const u8, stride * height) };

    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = if top_down { y } else { height - 1 - y };
        for px in bits[row * stride..row * stride + width * 4].as_chunks::<4>().0 {
            let a = px[3] as u32;
            let straight = |c: u8| (c as u32 * 255 + a / 2).checked_div(a).map_or(0, |v| v.min(255) as u8);
            rgba.extend_from_slice(&[straight(px[2]), straight(px[1]), straight(px[0]), px[3]]);
        }
    }
    Ok(raster::Image { width: width as u32, height: height as u32, rgba })
}
