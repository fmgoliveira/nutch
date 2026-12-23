//! Decoding a compressed image with WIC, scaled to the size it is shown at.

use nutch_core::provider::Result;
use nutch_core::store::Pixels;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamWithContentType};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

/// A square of `side` pixels from `encoded`. The caller's thread must have
/// COM initialized.
pub fn decode(encoded: &[u8], side: u32) -> Result<Pixels> {
    let side = side.clamp(1, 512);
    // SAFETY: the stream borrows `encoded`, which outlives every object made
    // from it here; the buffer is sized for `side` rows of `side` pixels.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(encoded)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&frame, side, side, WICBitmapInterpolationModeFant)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut data = vec![0u8; side as usize * side as usize * 4];
        converter.CopyPixels(std::ptr::null(), side * 4, &mut data)?;
        Ok(Pixels {
            width: side,
            height: side,
            data,
        })
    }
}

/// An app's logo is refused above this many bytes.
const LARGEST_LOGO: u64 = 1 << 21;

/// An app's logo out of the stream Windows gives for it, as [`decode`] has it.
pub fn read(stream: &IRandomAccessStreamWithContentType, side: u32) -> Result<Pixels> {
    let size = stream.Size()?;
    if size == 0 || size > LARGEST_LOGO {
        return Err("unusable logo size".into());
    }
    let reader = DataReader::CreateDataReader(stream)?;
    reader.LoadAsync(size as u32)?.join()?;
    let mut encoded = vec![0; size as usize];
    reader.ReadBytes(&mut encoded)?;
    decode(&encoded, side)
}

/// Files above this are not read.
const LARGEST_FILE: u64 = 8 << 20;

/// The picture in `path`, filling `width` by `height` pixels: scaled to cover
/// them and cut at the middle. The caller's thread must have COM initialized.
pub fn cover(path: &std::path::Path, width: u32, height: u32) -> Result<Pixels> {
    if std::fs::metadata(path)?.len() > LARGEST_FILE {
        return Err("the picture is too large".into());
    }
    let encoded = std::fs::read(path)?;
    let (width, height) = (width.clamp(1, 1024), height.clamp(1, 1024));
    // SAFETY: the stream borrows `encoded`, which outlives every object made
    // from it here; the buffer is sized for `height` rows of `width` pixels.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(&encoded)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut from_width, mut from_height) = (0, 0);
        frame.GetSize(&mut from_width, &mut from_height)?;
        if from_width == 0 || from_height == 0 {
            return Err("an empty picture".into());
        }
        let scale = (f64::from(width) / f64::from(from_width))
            .max(f64::from(height) / f64::from(from_height));
        let scaled_width = ((f64::from(from_width) * scale).ceil() as u32).max(width);
        let scaled_height = ((f64::from(from_height) * scale).ceil() as u32).max(height);
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(
            &frame,
            scaled_width,
            scaled_height,
            WICBitmapInterpolationModeFant,
        )?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let middle = WICRect {
            X: ((scaled_width - width) / 2) as i32,
            Y: ((scaled_height - height) / 2) as i32,
            Width: width as i32,
            Height: height as i32,
        };
        let mut data = vec![0u8; width as usize * height as usize * 4];
        converter.CopyPixels(&middle, width * 4, &mut data)?;
        Ok(Pixels {
            width,
            height,
            data,
        })
    }
}
