//! Optional Windows-host XG library for comparing texture layouts.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
    LoadLibraryExW,
};

use super::{HRESULT, ResourceDesc, This};

type Suggest = unsafe extern "system" fn(*const ResourceDesc, u32, *mut u32) -> HRESULT;
type Create = unsafe extern "system" fn(*const ResourceDesc, *mut This) -> HRESULT;

pub(super) struct Api {
    pub suggest: Suggest,
    pub create: Create,
}

pub(super) fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let configured = std::env::var_os("VICTORY_XG_HOST_DLL")?;
        let path = Path::new(&configured);
        if !path.is_absolute() {
            tracing::warn!("VICTORY_XG_HOST_DLL must be an absolute path");
            return None;
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the path is NUL-terminated. Search the explicit DLL's directory and System32.
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            tracing::warn!(?path, error = %std::io::Error::last_os_error(), "could not load host XG");
            return None;
        }

        // SAFETY: the loaded module is valid and the export names are NUL-terminated.
        let (suggest, create) = unsafe {
            (
                GetProcAddress(module, c"XGSuggestSwizzleMode".as_ptr().cast()),
                GetProcAddress(module, c"XGCreateTextureComputer".as_ptr().cast()),
            )
        };
        let (Some(suggest), Some(create)) = (suggest, create) else {
            // SAFETY: no exports or objects from this module have been handed to the title.
            unsafe { FreeLibrary(module) };
            tracing::warn!(?path, "host XG is missing texture layout exports");
            return None;
        };
        tracing::info!(?path, "using host XG for texture layout and subresource copies");
        // SAFETY: these named exports use the declared ABI. Keep the module loaded for
        // the lifetime of any objects its factory returns.
        Some(unsafe {
            Api {
                suggest: std::mem::transmute::<_, Suggest>(suggest),
                create: std::mem::transmute::<_, Create>(create),
            }
        })
    })
    .as_ref()
}
