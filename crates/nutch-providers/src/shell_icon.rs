//! An app's icon as the shell draws it in its app list.

use nutch_core::provider::Result;
use nutch_core::store::Pixels;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::core::HSTRING;

/// The icon of the app with this application user model id, `side` pixels
/// square. The caller's thread must have COM initialized.
pub fn of_app(id: &str, side: u32) -> Result<Pixels> {
    if id.is_empty() {
        return Err("no app id".into());
    }
    let side = side.clamp(1, 256);
    let name = HSTRING::from(format!("shell:AppsFolder\\{id}"));
    let size = SIZE {
        cx: side as i32,
        cy: side as i32,
    };
    // SAFETY: a valid name; the bitmap returned is deleted after its pixels
    // are copied.
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&name, None)?;
        let bitmap = factory.GetImage(size, SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT)?;
        let pixels = pixels(bitmap, side, side);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

/// The thumbnail of a file, or its icon where it has none (always with
/// `icon_only`), fitted into `side` pixels. The caller's thread must have COM
/// initialized.
pub fn of_path(path: &str, side: u32, icon_only: bool) -> Result<Pixels> {
    let side = side.clamp(1, 256);
    let name = HSTRING::from(path);
    let size = SIZE {
        cx: side as i32,
        cy: side as i32,
    };
    let flags = match icon_only {
        true => SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT,
        false => SIIGBF_RESIZETOFIT,
    };
    // SAFETY: a valid name; the bitmap returned is deleted after its pixels
    // are copied, and its size is read from the bitmap itself.
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&name, None)?;
        let bitmap = factory.GetImage(size, flags)?;
        let mut object = BITMAP::default();
        let length = size_of::<BITMAP>() as i32;
        let read = GetObjectW(bitmap.into(), length, Some((&raw mut object).cast()));
        let (width, height) = (object.bmWidth, object.bmHeight);
        let pixels = if read == 0 || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            Err("the thumbnail cannot be read".into())
        } else {
            pixels(bitmap, width as u32, height as u32)
        };
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

/// The premultiplied pixels of a 32-bit bitmap, top row first.
///
/// # Safety
/// `bitmap` must be a live bitmap handle.
unsafe fn pixels(bitmap: HBITMAP, width: u32, height: u32) -> Result<Pixels> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: the buffer holds `height` rows of `width` pixels, as `info` asks.
    let rows = unsafe {
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            height,
            Some(data.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        rows
    };
    if rows != height as i32 {
        return Err("the picture cannot be read".into());
    }
    // A thumbnail without an alpha channel reads as all transparent.
    let (quads, _) = data.as_chunks_mut::<4>();
    if quads.iter().all(|pixel| pixel[3] == 0) {
        quads.iter_mut().for_each(|pixel| pixel[3] = 255);
    }
    Ok(Pixels {
        width,
        height,
        data,
    })
}
