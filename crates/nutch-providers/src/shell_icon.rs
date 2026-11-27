//! An app's icon as the shell draws it in its app list.

use nutch_core::provider::Result;
use nutch_core::store::Pixels;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, HBITMAP,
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
        let pixels = pixels(bitmap, side);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

/// The premultiplied pixels of a square 32-bit bitmap, top row first.
///
/// # Safety
/// `bitmap` must be a live bitmap handle.
unsafe fn pixels(bitmap: HBITMAP, side: u32) -> Result<Pixels> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side as i32,
            biHeight: -(side as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; side as usize * side as usize * 4];
    // SAFETY: the buffer holds `side` rows of `side` pixels, as `info` asks.
    let rows = unsafe {
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            side,
            Some(data.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        rows
    };
    if rows != side as i32 {
        return Err("the icon cannot be read".into());
    }
    Ok(Pixels {
        width: side,
        height: side,
        data,
    })
}
