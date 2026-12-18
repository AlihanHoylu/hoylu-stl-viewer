use std::ffi::c_void;
use std::io::{self, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, E_UNEXPECTED, ERROR_FILE_NOT_FOUND, HMODULE,
    S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, HBITMAP};
use windows::Win32::System::Com::{
    IClassFactory, IClassFactory_Impl, IStream, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
    GetModuleHandleExW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithStream, IInitializeWithStream_Impl};
use windows::Win32::UI::Shell::{
    IThumbnailProvider, IThumbnailProvider_Impl, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, WTS_ALPHATYPE,
    WTSAT_ARGB,
};
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, implement};

const CLSID: GUID = GUID::from_u128(super::CLSID);
/// Shell extension slot for thumbnail providers (IID of `IThumbnailProvider`).
const THUMBNAIL_SLOT: &str = "{e357fccd-a995-4576-b01f-234630154e96}";
/// Explorer rarely asks for more than 256 px; the cap bounds memory use.
const MAX_SIZE: u32 = 1024;

/// Objects and server locks still alive; the DLL may only unload at zero.
static LIVE: AtomicUsize = AtomicUsize::new(0);

struct Live;

impl Live {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        Live
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The handler is registered with `ThreadingModel=Apartment`, so COM only
/// calls it, and the stream it was given, from the apartment that created it.
/// The stream is also released there, at the end of `GetThumbnail`.
struct ApartmentStream(IStream);
unsafe impl Send for ApartmentStream {}

#[implement(IThumbnailProvider, IInitializeWithStream)]
struct StlThumbnail {
    stream: Mutex<Option<ApartmentStream>>,
    _live: Live,
}

impl IInitializeWithStream_Impl for StlThumbnail_Impl {
    fn Initialize(&self, stream: Ref<IStream>, _mode: u32) -> windows_core::Result<()> {
        let stream = stream.ok()?.clone();
        let mut slot = self.stream.lock().map_err(|_| E_UNEXPECTED)?;
        if slot.is_some() {
            return Err(E_UNEXPECTED.into());
        }
        *slot = Some(ApartmentStream(stream));
        Ok(())
    }
}

impl IThumbnailProvider_Impl for StlThumbnail_Impl {
    fn GetThumbnail(&self, cx: u32, bitmap: *mut HBITMAP, alpha: *mut WTS_ALPHATYPE) -> windows_core::Result<()> {
        if bitmap.is_null() || alpha.is_null() {
            return Err(E_POINTER.into());
        }
        let stream = self.stream.lock().map_err(|_| E_UNEXPECTED)?.take().ok_or(E_UNEXPECTED)?;
        let size = cx.clamp(16, MAX_SIZE);
        // A panic must never unwind into the shell; a bad file just gets no thumbnail.
        let image = catch_unwind(AssertUnwindSafe(|| raster::render_stl(StreamReader(&stream.0), size)))
            .map_err(|_| E_FAIL)?
            .map_err(|_| E_FAIL)?;
        let hbitmap = to_hbitmap(&image)?;
        unsafe {
            *bitmap = hbitmap;
            *alpha = WTSAT_ARGB;
        }
        Ok(())
    }
}

/// `Read + Seek` over a COM stream.
struct StreamReader<'a>(&'a IStream);

impl Read for StreamReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut read = 0u32;
        let len = buf.len().min(u32::MAX as usize) as u32;
        // S_FALSE (fewer bytes than asked) is a success code that marks the end.
        let hr = unsafe { self.0.Read(buf.as_mut_ptr().cast(), len, Some(&mut read)) };
        hr.ok().map_err(io::Error::other)?;
        Ok(read as usize)
    }
}

impl Seek for StreamReader<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let (offset, origin) = match pos {
            SeekFrom::Start(n) => (n as i64, STREAM_SEEK_SET),
            SeekFrom::End(n) => (n, STREAM_SEEK_END),
            SeekFrom::Current(n) => (n, STREAM_SEEK_CUR),
        };
        let mut position = 0u64;
        unsafe { self.0.Seek(offset, origin, Some(&mut position)) }.map_err(io::Error::other)?;
        Ok(position)
    }
}

/// Top-down 32-bit DIB with premultiplied alpha, as `WTSAT_ARGB` requires.
fn to_hbitmap(image: &raster::Image) -> windows_core::Result<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: image.width as i32,
            biHeight: -(image.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = null_mut();
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
    let pixels = image.to_premultiplied_bgra();
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len()) };
    Ok(bitmap)
}

#[implement(IClassFactory)]
struct Factory {
    _live: Live,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        if object.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *object = null_mut() };
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let handler: IUnknown = StlThumbnail { stream: Mutex::new(None), _live: Live::new() }.into();
        unsafe { handler.query(iid, object) }.ok()
    }

    fn LockServer(&self, lock: BOOL) -> windows_core::Result<()> {
        if lock.as_bool() {
            LIVE.fetch_add(1, Ordering::SeqCst);
        } else {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
    if object.is_null() {
        return E_POINTER;
    }
    unsafe { *object = null_mut() };
    if clsid.is_null() || unsafe { *clsid } != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory { _live: Live::new() }.into();
    unsafe { factory.query(iid, object) }
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE.load(Ordering::SeqCst) == 0 { S_OK } else { S_FALSE }
}

/// Called by `regsvr32`; writes the per-user registration.
#[unsafe(no_mangle)]
extern "system" fn DllRegisterServer() -> HRESULT {
    guard(register)
}

#[unsafe(no_mangle)]
extern "system" fn DllUnregisterServer() -> HRESULT {
    guard(unregister)
}

fn guard(f: fn() -> windows_core::Result<()>) -> HRESULT {
    match catch_unwind(f) {
        Ok(Ok(())) => S_OK,
        Ok(Err(e)) => e.code(),
        Err(_) => E_UNEXPECTED,
    }
}

fn clsid_string() -> String {
    format!("{{{CLSID:?}}}")
}

fn clsid_key() -> String {
    format!(r"Software\Classes\CLSID\{}", clsid_string())
}

fn slot_key() -> String {
    format!(r"Software\Classes\.stl\ShellEx\{THUMBNAIL_SLOT}")
}

fn register() -> windows_core::Result<()> {
    let dll = module_path()?;
    let clsid = clsid_string();
    set_string(&clsid_key(), None, concat!(env!("PRODUCT_NAME"), " STL Thumbnail Provider"))?;
    set_string(&format!(r"{}\InprocServer32", clsid_key()), None, &dll)?;
    set_string(&format!(r"{}\InprocServer32", clsid_key()), Some("ThreadingModel"), "Apartment")?;
    set_string(&slot_key(), None, &clsid)?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

fn unregister() -> windows_core::Result<()> {
    // Leave the .stl slot alone if another handler has taken it over since.
    if get_string(&slot_key())?.is_some_and(|v| v.eq_ignore_ascii_case(&clsid_string())) {
        delete_tree(&slot_key())?;
    }
    delete_tree(&clsid_key())?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn set_string(path: &str, name: Option<&str>, value: &str) -> windows_core::Result<()> {
    let path = wide(path);
    let name = name.map(wide);
    let data = wide(value);
    let mut key = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
        .ok()?;
        let bytes = std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2);
        let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
        let result = RegSetValueExW(key, name, None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        result.ok()
    }
}

/// Default value of an HKCU key, or `None` if the key does not exist.
fn get_string(path: &str) -> windows_core::Result<Option<String>> {
    let path = wide(path);
    let mut buf = vec![0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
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

fn delete_tree(path: &str) -> windows_core::Result<()> {
    let path = wide(path);
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) };
    if status == ERROR_FILE_NOT_FOUND { Ok(()) } else { status.ok() }
}

/// Full path of this DLL, for `InprocServer32`.
fn module_path() -> windows_core::Result<String> {
    let mut module = HMODULE::default();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(module_path as *const u16),
            &mut module,
        )?;
    }
    let mut buf = vec![0u16; 32 * 1024];
    let len = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    if len == 0 {
        return Err(windows_core::Error::from_thread());
    }
    Ok(String::from_utf16_lossy(&buf[..len]))
}
