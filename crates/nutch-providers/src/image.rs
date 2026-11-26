//! Decoding a compressed image with WIC, scaled to the size it is shown at.

use nutch_core::provider::Result;
use nutch_core::store::Pixels;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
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
