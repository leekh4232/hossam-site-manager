//! 파일을 운영체제 휴지통으로 옮김. 옮길 수 없으면 영구 삭제하지 않고 파일을 그대로 둔 채 오류를 냄.

use std::path::Path;

use crate::util::{HsmError, Result};

pub fn trash(path: &Path) -> Result<()> {
    send(path).map_err(|why| HsmError(format!("휴지통으로 옮기지 못함: {}: {why}", path.display())))
}

#[cfg(target_os = "macos")]
fn send(path: &Path) -> std::result::Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| e.localizedDescription().to_string())
    })
}

#[cfg(windows)]
fn send(path: &Path) -> std::result::Result<(), String> {
    windows_bin::send(path).map_err(|e| e.message())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn send(_path: &Path) -> std::result::Result<(), String> {
    Err("이 운영체제에서는 되지 않음".into())
}

/// SHFileOperationW 는 FOF_WANTNUKEWARNING 을 줘도 네트워크 드라이브나 휴지통을 끈 드라이브의 파일을 묻지 않고 영구 삭제함.
/// 그래서 IFileOperation 이 지우기 바로 전에 휴지통으로 갈지 알려 주는 PreDeleteItem 에서 막음
#[cfg(windows)]
mod windows_bin {
    use std::path::Path;

    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IBindCtx};
    use windows::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NO_UI, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
        SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };
    use windows_core::{Error, HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

    pub fn send(path: &Path) -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let done = delete(path);
            CoUninitialize();
            done
        }
    }

    unsafe fn delete(path: &Path) -> Result<()> {
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOperationFlags(FOF_NO_UI | FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>)?;
            let sink: IFileOperationProgressSink = OnlyRecycle.into();
            op.DeleteItem(&item, &sink)?;
            op.PerformOperations()?;
            if op.GetAnyOperationsAborted()?.as_bool() || path.exists() { Err(refused()) } else { Ok(()) }
        }
    }

    fn refused() -> Error {
        Error::new(E_ABORT, "휴지통에 넣을 수 없는 위치이거나 휴지통이 꺼져 있음")
    }

    #[implement(IFileOperationProgressSink)]
    struct OnlyRecycle;

    #[rustfmt::skip]
    impl IFileOperationProgressSink_Impl for OnlyRecycle_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 { Err(refused()) } else { Ok(()) }
        }
        fn StartOperations(&self) -> Result<()> { Ok(()) }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> { Ok(()) }
        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
        fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> { Ok(()) }
        fn ResetTimer(&self) -> Result<()> { Ok(()) }
        fn PauseTimer(&self) -> Result<()> { Ok(()) }
        fn ResumeTimer(&self) -> Result<()> { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 휴지통에 든 항목 수
    #[cfg(windows)]
    fn count() -> i64 {
        use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
        let mut info: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<SHQUERYRBINFO>() as u32;
        unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
        info.i64NumItems
    }

    /// 시험 파일(hsm-trash-*)은 휴지통에 남음
    #[test]
    fn keeps_a_copy() {
        let path = std::env::temp_dir().join(format!("hsm-trash-{} 시험.txt", std::process::id()));
        std::fs::write(&path, "x").unwrap();
        #[cfg(windows)]
        let before = count();
        trash(&path).unwrap();
        assert!(!path.exists());
        #[cfg(windows)]
        assert_eq!(count(), before + 1);
        assert!(trash(&path).is_err());
    }

    /// 휴지통에 넣을 수 없는 네트워크 경로의 파일은 지우지 않고 오류를 냄
    #[cfg(windows)]
    #[test]
    fn never_deletes_for_good() {
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        let path = std::path::PathBuf::from(format!(r"\\localhost\{}", dir.replacen(':', "$", 1))).join(format!("hsm-net-{}.txt", std::process::id()));
        if std::fs::write(&path, "x").is_err() {
            return; // 관리 공유가 꺼진 컴퓨터
        }
        let result = trash(&path);
        assert!(result.is_err() && path.exists(), "{result:?}");
        std::fs::remove_file(&path).unwrap();
    }
}
