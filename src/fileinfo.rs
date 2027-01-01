use std::path::Path;
use std::time::SystemTime;

pub struct FileMeta {
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub version: Option<String>,
}

pub fn read_meta(path: &Path) -> Result<FileMeta, String> {
    let md = std::fs::metadata(path).map_err(|e| e.to_string())?;
    Ok(FileMeta {
        size: md.len(),
        modified: md.modified().ok(),
        version: file_version(path),
    })
}

/// Reads `VS_FIXEDFILEINFO.dwFileVersion` of a Windows PE file (exe/dll).
#[cfg(windows)]
pub fn file_version(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            wide.as_ptr(),
            0,
            size,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
        ) == 0
        {
            return None;
        }
        let mut info: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let sub: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
        if VerQueryValueW(
            buf.as_ptr() as *const core::ffi::c_void,
            sub.as_ptr(),
            &mut info,
            &mut len,
        ) == 0
            || info.is_null()
            || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let ffi = std::ptr::read_unaligned(info as *const VS_FIXEDFILEINFO);
        if ffi.dwSignature != 0xFEEF04BD {
            return None;
        }
        let major = (ffi.dwFileVersionMS >> 16) & 0xffff;
        let minor = ffi.dwFileVersionMS & 0xffff;
        let patch = (ffi.dwFileVersionLS >> 16) & 0xffff;
        let build = ffi.dwFileVersionLS & 0xffff;
        Some(format!("{major}.{minor}.{patch}.{build}"))
    }
}

#[cfg(not(windows))]
pub fn file_version(_path: &Path) -> Option<String> {
    None
}

/// Physical screen cursor position (x, y), used while OLE drag-and-drop is in
/// progress because egui receives no pointer-move events during the drag.
#[cfg(windows)]
pub fn cursor_pos_screen() -> Option<(f32, f32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut pt = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut pt) } != 0 {
        Some((pt.x as f32, pt.y as f32))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn cursor_pos_screen() -> Option<(f32, f32)> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn reads_pe_version() {
        for name in ["notepad.exe", "kernel32.dll", "cmd.exe"] {
            let path = PathBuf::from(r"C:\Windows\System32").join(name);
            if path.exists() {
                let version = file_version(&path).expect("PE file should have a version resource");
                println!("{name} version: {version}");
                let parts: Vec<&str> = version.split('.').collect();
                assert_eq!(parts.len(), 4, "unexpected version: {version}");
                assert!(parts.iter().all(|p| p.parse::<u16>().is_ok()));
            }
        }
    }

    #[test]
    fn non_pe_has_no_version() {
        let path = std::env::temp_dir().join("lhash-unit-nonpe.txt");
        std::fs::write(&path, b"plain text").unwrap();
        assert_eq!(file_version(&path), None);
        let _ = std::fs::remove_file(&path);
    }
}
