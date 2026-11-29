// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Preview pictures, made lazily and cached. Originals are only read.

use crate::classify::Kind;
use crate::thumbs_native;
use crate::util::{self, long_path, path_key};
use anyhow::{anyhow, bail, Context, Result};
use image::{DynamicImage, RgbaImage};
use std::path::{Path, PathBuf};

pub const SIZES: [u32; 3] = [96, 256, 1280];

fn snap(size: u32) -> u32 {
    SIZES
        .into_iter()
        .find(|&s| s >= size)
        .unwrap_or(SIZES[SIZES.len() - 1])
}

/// Ask the Windows Shell, which covers video, HEIC and RAW when the codecs are
/// installed, and reuses the system thumbnail cache.
fn from_shell(path: &str, size: u32) -> windows::core::Result<DynamicImage> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
        SIIGBF_THUMBNAILONLY,
    };

    let name = HSTRING::from(util::strip_verbatim(path));
    // SAFETY: COM is initialised by the caller. Every GDI object created here is
    // released before returning, and the pixel buffer matches the header.
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
        let bitmap = factory.GetImage(
            SIZE {
                cx: size as i32,
                cy: size as i32,
            },
            SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY,
        )?;
        let mut info = BITMAP::default();
        let got = GetObjectW(
            bitmap.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut info as *mut BITMAP).cast()),
        );
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut pixels = vec![0u8; (w.max(0) as usize) * (h.max(0) as usize) * 4];
        let mut lines = 0;
        if got != 0 && w > 0 && h > 0 && w <= 8192 && h <= 8192 {
            let mut header = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    // Negative height asks for rows from the top down.
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = GetDC(None);
            lines = GetDIBits(
                dc,
                bitmap,
                0,
                h as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
        }
        let _ = DeleteObject(bitmap.into());
        if lines == 0 {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        let opaque = pixels.chunks_exact(4).all(|p| p[3] == 0);
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
        }
        let img = RgbaImage::from_raw(w as u32, h as u32, pixels)
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        Ok(DynamicImage::ImageRgba8(img))
    }
}

/// Decode with the built-in decoders when Windows has no thumbnail.
fn from_decoder(path: &str, size: u32) -> Result<DynamicImage> {
    let mut reader = image::ImageReader::open(long_path(Path::new(path)))?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    // Refuse images that would need an unreasonable amount of memory.
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().context("Cannot decode this picture")?;
    Ok(img.thumbnail(size, size))
}

/// A small picture of the file. Requires COM on the calling thread.
pub fn render(path: &str, size: u32) -> Result<DynamicImage> {
    let meta = std::fs::metadata(long_path(Path::new(path)))?;
    use std::os::windows::fs::MetadataExt;
    if crate::winfs::is_cloud_only(meta.file_attributes()) {
        bail!("This file is only in the cloud");
    }
    let kind = Kind::of_extension(&util::extension_of(path));
    from_shell(path, size)
        .map_err(|e| anyhow!(e))
        .or_else(|shell| match kind {
            Kind::Video => thumbs_native::video_frame(path, size).context(shell),
            Kind::Image => from_decoder(path, size)
                .or_else(|_| thumbs_native::picture(path, size))
                .context(shell),
            _ => Err(shell),
        })
        .map(|img| {
            if img.width() > size || img.height() > size {
                img.thumbnail(size, size)
            } else {
                img
            }
        })
}

/// Path of the cached JPEG for a file, creating it if needed.
pub fn cached(cache: &Path, path: &str, size: u32) -> Result<PathBuf> {
    let size = snap(size);
    let meta = std::fs::metadata(long_path(Path::new(path)))
        .with_context(|| format!("Cannot read {path}"))?;
    let key = format!(
        "{}|{}|{}|{size}",
        path_key(path),
        meta.len(),
        util::file_mtime(&meta)
    );
    let hex = blake3::hash(key.as_bytes()).to_hex();
    let file = cache.join(&hex[..2]).join(format!("{}.jpg", &hex[..32]));
    if file.is_file() {
        return Ok(file);
    }
    let img = render(path, size)?;
    std::fs::create_dir_all(file.parent().expect("has parent"))?;
    let tmp = file.with_extension(format!("{:?}.tmp", std::thread::current().id()).replace(['(', ')'], ""));
    let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
        .encode_image(&DynamicImage::ImageRgb8(img.to_rgb8()))?;
    drop(out.into_inner()?);
    std::fs::rename(&tmp, &file)?;
    Ok(file)
}

/// Delete the least recently written thumbnails until under the limit. Only
/// files inside the app's own cache folder are touched.
pub fn trim(cache: &Path, limit_bytes: u64) -> Result<u64> {
    let mut files = Vec::new();
    let mut total = 0u64;
    for sub in std::fs::read_dir(cache)?.flatten() {
        let name = sub.file_name();
        if name.len() != 2 || !sub.file_type()?.is_dir() {
            continue;
        }
        for f in std::fs::read_dir(sub.path())?.flatten() {
            let m = f.metadata()?;
            let ext_ok = f.path().extension().is_some_and(|e| e == "jpg" || e == "tmp");
            if m.is_file() && ext_ok {
                total += m.len();
                files.push((m.modified()?, m.len(), f.path()));
            }
        }
    }
    files.sort();
    let mut removed = 0;
    for (_, len, path) in files {
        if total <= limit_bytes {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
            removed += len;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_decoders_read_pictures_and_turn_phone_video() {
        let d = crate::util::test_dir();
        let _com = crate::media::Com::init();
        let still = d.path().join("wide.png");
        RgbaImage::from_pixel(800, 400, image::Rgba([20, 40, 220, 255]))
            .save(&still)
            .unwrap();
        let a = thumbs_native::picture(&still.to_string_lossy(), 256)
            .unwrap()
            .to_rgb8();
        assert_eq!((a.width(), a.height()), (256, 128));
        assert!(a.get_pixel(10, 10)[2] > 150, "channels are in order");

        // Left half red, right half blue, flagged as needing a quarter turn.
        let flat = d.path().join("flat.mp4");
        let turned = d.path().join("turned.mp4");
        let ffmpeg = |args: &[&str]| {
            std::process::Command::new("ffmpeg")
                .args(["-loglevel", "error", "-y"])
                .args(args)
                .status()
                .map(|s| s.success())
        };
        let made = ffmpeg(&[
            "-f", "lavfi", "-i", "color=c=red:s=160x240:d=1", "-f", "lavfi", "-i",
            "color=c=blue:s=160x240:d=1", "-filter_complex", "hstack", "-c:v", "mpeg4",
            "-pix_fmt", "yuv420p", &flat.to_string_lossy(),
        ]);
        if !matches!(made, Ok(true)) {
            eprintln!("ffmpeg is not available, so the video part was skipped");
            return;
        }
        let upright = thumbs_native::video_frame(&flat.to_string_lossy(), 256)
            .unwrap()
            .to_rgb8();
        assert!(upright.width() > upright.height());
        let left = upright.get_pixel(upright.width() / 4, upright.height() / 2);
        assert!(left[0] > 150 && left[2] < 100, "upright rows and colours: {left:?}");

        // ffmpeg's display rotation is anticlockwise, like the file's own note.
        assert!(matches!(
            ffmpeg(&["-display_rotation", "90", "-i", &flat.to_string_lossy(), "-c", "copy",
                     &turned.to_string_lossy()]),
            Ok(true)
        ));
        let side = thumbs_native::video_frame(&turned.to_string_lossy(), 256)
            .unwrap()
            .to_rgb8();
        assert!(side.height() > side.width(), "{}x{}", side.width(), side.height());
        // ffmpeg applies the same note when it decodes, so it gives the truth.
        let truth_file = d.path().join("truth.png");
        assert!(matches!(
            ffmpeg(&["-i", &turned.to_string_lossy(), "-frames:v", "1", &truth_file.to_string_lossy()]),
            Ok(true)
        ));
        let truth = image::open(truth_file).unwrap().to_rgb8();
        for quarter in [1, 3] {
            let at = |i: &image::RgbImage| {
                let p = i.get_pixel(i.width() / 2, i.height() * quarter / 4);
                (p[0] > 150, p[2] > 150)
            };
            assert_eq!(at(&side), at(&truth), "quarter {quarter}");
        }
    }

    #[test]
    fn makes_and_reuses_a_thumbnail() {
        let d = crate::util::test_dir();
        let src = d.path().join("red.png");
        RgbaImage::from_pixel(800, 600, image::Rgba([200, 30, 30, 255]))
            .save(&src)
            .unwrap();
        let _com = crate::media::Com::init();
        let cache = d.path().join("cache");
        let a = cached(&cache, &src.to_string_lossy(), 200).unwrap();
        let img = image::open(&a).unwrap().to_rgb8();
        assert!(img.width() <= 256 && img.width() >= 96);
        let p = img.get_pixel(img.width() / 2, img.height() / 2);
        assert!(p[0] > 150 && p[2] < 90, "colour channels are in order: {p:?}");
        assert_eq!(cached(&cache, &src.to_string_lossy(), 256).unwrap(), a);
        assert!(trim(&cache, 0).unwrap() > 0);
        assert!(src.exists());
    }
}
