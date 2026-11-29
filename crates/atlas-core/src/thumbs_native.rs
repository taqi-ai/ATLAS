// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Previews read straight through Windows' own decoders, for files the Shell
//! returns nothing for. This happens in cloud-synced folders, where the Shell
//! asks the cloud provider, which may have no preview of a file on this PC.

use crate::util;
use anyhow::{bail, Result};
use image::{DynamicImage, RgbaImage};
use windows::core::{HSTRING, PCWSTR};

/// Still pictures through the Windows Imaging Component, which covers HEIC and
/// camera RAW when their codecs are installed. Requires COM on this thread.
pub fn picture(path: &str, size: u32) -> Result<DynamicImage> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

    let name = HSTRING::from(util::strip_verbatim(path));
    // SAFETY: COM is initialised by the caller, the string outlives the calls
    // and the pixel buffer matches the size and stride passed with it.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            PCWSTR(name.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            bail!("The picture has no size");
        }
        let scale = (f64::from(size) / f64::from(w.max(h))).min(1.0);
        let tw = ((f64::from(w) * scale).round() as u32).max(1);
        let th = ((f64::from(h) * scale).round() as u32).max(1);
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut pixels = vec![0u8; tw as usize * th as usize * 4];
        converter.CopyPixels(std::ptr::null(), tw * 4, &mut pixels)?;
        let img = RgbaImage::from_raw(tw, th, pixels)
            .ok_or_else(|| anyhow::anyhow!("The picture could not be read"))?;
        Ok(DynamicImage::ImageRgba8(img))
    }
}

/// One frame from the start of a video through Media Foundation. The rest of
/// the video is never decoded. Requires COM on this thread.
pub fn video_frame(path: &str, size: u32) -> Result<DynamicImage> {
    use windows::Win32::Media::MediaFoundation::*;
    use std::sync::OnceLock;

    static STARTED: OnceLock<bool> = OnceLock::new();
    // SAFETY: started once for the life of the process.
    let started = *STARTED.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() });
    if !started {
        bail!("Windows video support is not available");
    }
    let name = HSTRING::from(util::strip_verbatim(path));
    const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: every interface is owned by this block, and the locked buffer is
    // only read within the length Media Foundation reports.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or_else(|| anyhow::anyhow!("No attributes"))?;
        // Lets the reader convert whatever the codec produces to RGB.
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(PCWSTR(name.as_ptr()), &attributes)?;
        let rotation = reader
            .GetNativeMediaType(STREAM, 0)
            .and_then(|t| t.GetUINT32(&MF_MT_VIDEO_ROTATION))
            .unwrap_or(0);
        let wanted = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(STREAM, None, &wanted)?;
        let mut sample = None;
        for _ in 0..60 {
            let mut flags = 0u32;
            reader.ReadSample(STREAM, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if sample.is_some() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let sample = sample.ok_or_else(|| anyhow::anyhow!("The video has no readable frame"))?;
        let format = reader.GetCurrentMediaType(STREAM)?;
        let frame = format.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((frame >> 32) as usize, (frame & 0xFFFF_FFFF) as usize);
        if w == 0 || h == 0 || w > 16_384 || h > 16_384 {
            bail!("Unexpected frame size");
        }
        let stride = format
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|s| s as i32)
            .unwrap_or(w as i32 * 4);
        let row = stride.unsigned_abs() as usize;
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut data = std::ptr::null_mut();
        let mut length = 0u32;
        buffer.Lock(&mut data, None, Some(&mut length))?;
        let mut pixels = vec![0u8; w * h * 4];
        let enough = row >= w * 4 && (length as usize) >= row * h;
        if enough {
            let source = std::slice::from_raw_parts(data, length as usize);
            for y in 0..h {
                // A negative stride means the rows run from the bottom up.
                let from = if stride < 0 { h - 1 - y } else { y } * row;
                for x in 0..w {
                    let s = &source[from + x * 4..from + x * 4 + 3];
                    pixels[(y * w + x) * 4..(y * w + x) * 4 + 4]
                        .copy_from_slice(&[s[2], s[1], s[0], 255]);
                }
            }
        }
        buffer.Unlock()?;
        if !enough {
            bail!("The frame is smaller than expected");
        }
        let img = RgbaImage::from_raw(w as u32, h as u32, pixels)
            .ok_or_else(|| anyhow::anyhow!("The frame could not be read"))?;
        let small = DynamicImage::ImageRgba8(img).thumbnail(size, size);
        // Phones record sideways and note how far to turn the picture.
        // `rotate90` turns clockwise.
        Ok(match rotation {
            90 => small.rotate90(),
            180 => small.rotate180(),
            270 => small.rotate270(),
            _ => small,
        })
    }
}
