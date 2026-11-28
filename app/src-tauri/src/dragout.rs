// Dragging files out of the window into Explorer or the slicer (docs/spec.md, "Drag and drop").
//
// Our own, in place of tauri-plugin-drag: that plugin canonicalizes every path first, which turns a
// store on a share (\\server\share\...) into the verbatim form \\?\UNC\server\share\..., which the
// shell can't make an item from, and it unwraps that failure on the main thread, so the whole app
// went down the moment a drag left the window. Here the store's own paths are handed to the shell
// as they are, and every failure comes back as an error.
//
// It must run on the main thread (the one with OLE initialized for the window), and it blocks there
// until the drop or the cancel: DoDragDrop runs its own message loop meanwhile.

use std::path::PathBuf;

/// How a drag ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Dropped,
    Cancelled,
}

#[cfg(windows)]
pub fn drag_files(paths: &[PathBuf]) -> Result<Ended, String> {
    imp::drag_files(paths)
}

#[cfg(not(windows))]
pub fn drag_files(_paths: &[PathBuf]) -> Result<Ended, String> {
    Err("Dragging out is only supported on Windows".into())
}

#[cfg(windows)]
mod imp {
    use super::Ended;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use windows::core::{implement, BOOL, HRESULT, PCWSTR};
    use windows::Win32::Foundation::{
        COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, POINT, S_OK, SIZE,
    };
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP, HGDIOBJ};
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICConvertBitmapSource,
        WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, DROPEFFECT, DROPEFFECT_COPY,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        BHID_DataObject, CLSID_DragDropHelper, IDragSourceHelper, ILCreateFromPathW, ILFree,
        SHCreateShellItemArrayFromIDLists, SHDRAGIMAGE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

    const ICON: &[u8] = include_bytes!("../icons/128x128.png");

    #[implement(IDropSource)]
    struct DropSource;

    impl IDropSource_Impl for DropSource_Impl {
        fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
            if escape.as_bool() {
                DRAGDROP_S_CANCEL
            } else if (keys & MK_LBUTTON) == MODIFIERKEYS_FLAGS(0) {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }

        fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    /// The item ids of the paths, freed when dropped.
    struct Pidls(Vec<*mut ITEMIDLIST>);

    impl Drop for Pidls {
        fn drop(&mut self) {
            for &p in &self.0 {
                unsafe { ILFree(Some(p)) };
            }
        }
    }

    fn wide(path: &PathBuf) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn drag_files(paths: &[PathBuf]) -> Result<Ended, String> {
        if paths.is_empty() {
            return Err("Nothing to drag".into());
        }
        // Already initialized on the window's thread; this only adds a reference, undone below.
        unsafe { OleInitialize(None) }.map_err(|e| format!("Couldn't start the drag: {e}"))?;
        let result = run(paths);
        unsafe { OleUninitialize() };
        result
    }

    fn run(paths: &[PathBuf]) -> Result<Ended, String> {
        let mut pidls = Pidls(Vec::with_capacity(paths.len()));
        for path in paths {
            let w = wide(path);
            let pidl = unsafe { ILCreateFromPathW(PCWSTR::from_raw(w.as_ptr())) };
            if pidl.is_null() {
                return Err(format!("Windows couldn't find {}", path.display()));
            }
            pidls.0.push(pidl);
        }
        let list: Vec<*const ITEMIDLIST> = pidls.0.iter().map(|p| p.cast_const()).collect();
        let data: IDataObject = unsafe {
            let items = SHCreateShellItemArrayFromIDLists(&list).map_err(|e| format!("Couldn't start the drag: {e}"))?;
            items.BindToHandler(None, &BHID_DataObject).map_err(|e| format!("Couldn't start the drag: {e}"))?
        };
        set_drag_image(&data);

        // The drag starts a moment after the pointer left the window. If the button is already up
        // by then, DoDragDrop would drop at once wherever the cursor is, so it's a cancel instead.
        if !button_down() {
            return Ok(Ended::Cancelled);
        }

        let source: IDropSource = DropSource.into();
        let mut effect = DROPEFFECT::default();
        let hr = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
        drop(pidls);
        if hr == DRAGDROP_S_DROP {
            Ok(Ended::Dropped)
        } else if hr == DRAGDROP_S_CANCEL {
            Ok(Ended::Cancelled)
        } else {
            Err(format!("The drag failed: {}", windows::core::Error::from_hresult(hr)))
        }
    }

    /// Whether the primary button is held. GetAsyncKeyState reads the physical buttons, so swapped
    /// buttons are allowed for.
    fn button_down() -> bool {
        let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let key = if swapped { VK_RBUTTON } else { VK_LBUTTON };
        (unsafe { GetAsyncKeyState(key.0 as i32) } as u16) & 0x8000 != 0
    }

    /// The app's icon under the cursor. Without it the drag still works, with the bare cursor.
    fn set_drag_image(data: &IDataObject) {
        let Ok((bitmap, width, height)) = icon_bitmap() else { return };
        let image = SHDRAGIMAGE {
            sizeDragImage: SIZE { cx: width, cy: height },
            ptOffset: POINT { x: width / 2, y: height - 8 },
            hbmpDragImage: bitmap,
            crColorKey: COLORREF(0),
        };
        unsafe {
            let helper: Result<IDragSourceHelper, _> = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER);
            // On success the helper owns the bitmap.
            if helper.and_then(|h| h.InitializeFromBitmap(&image, data)).is_err() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
        }
    }

    fn icon_bitmap() -> windows::core::Result<(HBITMAP, i32, i32)> {
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(ICON)?;
            let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let frame = decoder.GetFrame(0)?;
            let (mut w, mut h) = (0u32, 0u32);
            frame.GetSize(&mut w, &mut h)?;
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let converted = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame)?;
            converted.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
            let bitmap = CreateBitmap(w as i32, h as i32, 1, 32, Some(pixels.as_ptr().cast()));
            if bitmap.is_invalid() {
                return Err(windows::core::Error::from_thread());
            }
            Ok((bitmap, w as i32, h as i32))
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    // These run with the mouse button up: the shell is handed the files, then the drag is cancelled
    // before it starts, so nothing is dropped anywhere.
    #[test]
    fn hands_the_shell_the_files_and_never_drops_without_the_button() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.stl");
        let b = dir.path().join("b c.3mf");
        std::fs::write(&a, b"solid").unwrap();
        std::fs::write(&b, b"pk").unwrap();
        assert_eq!(drag_files(&[a, b]), Ok(Ended::Cancelled));
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let err = drag_files(&[dir.path().join("gone.stl")]).unwrap_err();
        assert!(err.contains("gone.stl"), "{err}");
    }

    #[test]
    fn a_share_path_is_handed_over_as_it_is() {
        // The verbatim form the old plugin made of a share path is one the shell refuses; the
        // plain form works.
        let verbatim = PathBuf::from(r"\?\UNC\localhost\c$\Windows\notepad.exe");
        assert!(drag_files(&[verbatim]).is_err());
        let plain = PathBuf::from(r"\localhost\c$\Windows\notepad.exe");
        if plain.exists() {
            assert_eq!(drag_files(&[plain]), Ok(Ended::Cancelled));
        }
    }
}
