//! The small icon of an executable as pixels.

use nutch_core::store::Pixels;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::HSTRING;

/// The first icon of the executable at `path`, at the large system size so it
/// scales down well; `None` if it has none.
pub fn of_exe(path: &str) -> Option<Pixels> {
    if path.is_empty() {
        return None;
    }
    let mut icon = HICON::default();
    // SAFETY: one valid out handle, which is destroyed below.
    unsafe {
        if ExtractIconExW(&HSTRING::from(path), 0, Some(&mut icon), None, 1) == 0
            || icon.is_invalid()
        {
            return None;
        }
        let pixels = pixels_of(icon);
        let _ = DestroyIcon(icon);
        pixels
    }
}

/// Premultiplied BGRA pixels of an icon.
fn pixels_of(icon: HICON) -> Option<Pixels> {
    let mut info = ICONINFO::default();
    // SAFETY: `info` is a valid out structure; both bitmaps it returns are
    // deleted before returning.
    unsafe {
        GetIconInfo(icon, &mut info).ok()?;
        let color = read(info.hbmColor);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        color
    }
}

fn read(bitmap: HBITMAP) -> Option<Pixels> {
    // SAFETY: the structures are sized as the calls require, and the buffer
    // holds width times height 32-bit pixels.
    unsafe {
        let mut object = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        if GetObjectW(bitmap.into(), size, Some((&raw mut object).cast())) == 0 {
            return None;
        }
        let (width, height) = (object.bmWidth, object.bmHeight);
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: rows from the top.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = vec![0u8; width as usize * height as usize * 4];
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(data.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        if rows == 0 {
            return None;
        }
        premultiply(&mut data);
        Some(Pixels {
            width: width as u32,
            height: height as u32,
            data,
        })
    }
}

/// Straight alpha to premultiplied. An icon without an alpha channel reads as
/// all transparent, so it is made opaque.
fn premultiply(data: &mut [u8]) {
    let (pixels, _) = data.as_chunks_mut::<4>();
    let no_alpha = pixels.iter().all(|pixel| pixel[3] == 0);
    for pixel in pixels {
        if no_alpha {
            pixel[3] = 255;
            continue;
        }
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = (u32::from(*channel) * alpha / 255) as u8;
        }
    }
}
