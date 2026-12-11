//! Source image to PS5 `icon0.png` and `pic0.dds`.

use std::path::Path;

use ddsfile::{AlphaMode, D3D10ResourceDimension, Dds, DxgiFormat, NewDxgiParams};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageReader, Rgba, RgbaImage};

use crate::{Error, Result};

pub const ICON_SIZE: (u32, u32) = (512, 512);
pub const BACKGROUND_SIZE: (u32, u32) = (3840, 2160);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Fill the target, cropping the overflow around the centre.
    Cover,
    /// Show the whole image over a blurred, filled copy of itself.
    Contain,
    /// Distort to the target shape.
    Stretch,
}

/// A region of the source, as fractions of its width and height.
#[derive(Debug, Clone, Copy)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn apply_crop(source: &DynamicImage, crop: Crop) -> DynamicImage {
    let (w, h) = (source.width(), source.height());
    // Clamped so rounding can never ask for an empty or out-of-bounds region.
    let at = |fraction: f64, size: u32| (fraction * f64::from(size)).round().max(0.0) as u32;
    let x = at(crop.x, w).min(w - 1);
    let y = at(crop.y, h).min(h - 1);
    let width = at(crop.width, w).clamp(1, w - x);
    let height = at(crop.height, h).clamp(1, h - y);
    source.crop_imm(x, y, width, height)
}

pub fn load(path: &Path) -> Result<DynamicImage> {
    // Sniff the content: downloaded files often carry the wrong extension.
    Ok(ImageReader::open(path)?.with_guessed_format()?.decode()?)
}

/// Resize `source` to exactly `size`. `crop` only applies to [`Fit::Cover`].
pub fn render(source: &DynamicImage, size: (u32, u32), fit: Fit, crop: Option<Crop>) -> RgbaImage {
    let (width, height) = size;
    let cropped;
    let source = match crop {
        Some(crop) if fit == Fit::Cover => {
            cropped = apply_crop(source, crop);
            &cropped
        }
        _ => source,
    };
    match fit {
        Fit::Stretch => source
            .resize_exact(width, height, FilterType::Lanczos3)
            .into_rgba8(),
        Fit::Cover => source
            .resize_to_fill(width, height, FilterType::Lanczos3)
            .into_rgba8(),
        Fit::Contain => {
            // Blur a small copy and scale it up; blurring at 4K is far slower.
            let small = source.resize_to_fill(width / 8, height / 8, FilterType::Triangle);
            let mut canvas = imageops::resize(
                &small.blur(6.0).into_rgba8(),
                width,
                height,
                FilterType::Triangle,
            );
            let front = source.resize(width, height, FilterType::Lanczos3).into_rgba8();
            let x = i64::from((width - front.width()) / 2);
            let y = i64::from((height - front.height()) / 2);
            imageops::overlay(&mut canvas, &front, x, y);
            canvas
        }
    }
}

/// Composite onto an opaque colour, leaving every pixel fully opaque.
pub fn flatten(image: &mut RgbaImage, colour: [u8; 3]) {
    for pixel in image.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        let blend = |c: u8, bg: u8| ((u32::from(c) * alpha + u32::from(bg) * (255 - alpha) + 127) / 255) as u8;
        *pixel = Rgba([
            blend(pixel[0], colour[0]),
            blend(pixel[1], colour[1]),
            blend(pixel[2], colour[2]),
            255,
        ]);
    }
}

pub fn write_icon(
    source: &DynamicImage,
    fit: Fit,
    crop: Option<Crop>,
    keep_alpha: bool,
    colour: [u8; 3],
    path: &Path,
) -> Result<()> {
    let mut icon = render(source, ICON_SIZE, fit, crop);
    if keep_alpha {
        icon.save_with_format(path, image::ImageFormat::Png)?;
    } else {
        flatten(&mut icon, colour);
        DynamicImage::ImageRgba8(icon)
            .into_rgb8()
            .save_with_format(path, image::ImageFormat::Png)?;
    }
    Ok(())
}

/// Encode an opaque image as a single-level BC7_UNORM DDS with a DX10 header.
pub fn to_bc7_dds(image: &RgbaImage) -> Result<Vec<u8>> {
    let (width, height) = image.dimensions();
    if width % 4 != 0 || height % 4 != 0 {
        return Err(Error::Invalid("BC7 needs dimensions divisible by 4".into()));
    }
    let fail = |e: ddsfile::Error| Error::Dds(e.to_string());
    let mut dds = Dds::new_dxgi(NewDxgiParams {
        height,
        width,
        depth: None,
        format: DxgiFormat::BC7_UNorm,
        mipmap_levels: None,
        array_layers: None,
        caps2: None,
        is_cubemap: false,
        resource_dimension: D3D10ResourceDimension::Texture2D,
        alpha_mode: AlphaMode::Unknown,
    })
    .map_err(fail)?;
    let surface = intel_tex_2::RgbaSurface {
        data: image.as_raw(),
        width,
        height,
        stride: width * 4,
    };
    dds.data = intel_tex_2::bc7::compress_blocks(&intel_tex_2::bc7::opaque_basic_settings(), &surface);

    let mut bytes = Vec::new();
    dds.write(&mut bytes).map_err(fail)?;
    Ok(bytes)
}

/// Write `pic0.dds`, `pic1.dds` and a `pic0.png` preview into `dir`.
pub fn write_background(
    source: &DynamicImage,
    fit: Fit,
    crop: Option<Crop>,
    colour: [u8; 3],
    dir: &Path,
) -> Result<()> {
    let mut background = render(source, BACKGROUND_SIZE, fit, crop);
    flatten(&mut background, colour);
    let dds = to_bc7_dds(&background)?;
    std::fs::write(dir.join("pic0.dds"), &dds)?;
    std::fs::write(dir.join("pic1.dds"), &dds)?;
    DynamicImage::ImageRgba8(background)
        .into_rgb8()
        .save_with_format(dir.join("pic0.png"), image::ImageFormat::Png)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tall_source() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(300, 900, Rgba([200, 40, 40, 128])))
    }

    #[test]
    fn both_fit_modes_produce_the_exact_size() {
        for fit in [Fit::Cover, Fit::Contain, Fit::Stretch] {
            assert_eq!(render(&tall_source(), ICON_SIZE, fit, None).dimensions(), ICON_SIZE);
        }
    }

    #[test]
    fn crop_selects_the_requested_region() {
        let source = DynamicImage::ImageRgba8(RgbaImage::from_fn(100, 100, |x, _| {
            Rgba([if x < 50 { 0 } else { 255 }, 0, 0, 255])
        }));
        let right = Crop { x: 0.6, y: 0.0, width: 0.4, height: 0.4 };
        let out = render(&source, ICON_SIZE, Fit::Cover, Some(right));
        assert_eq!(out.get_pixel(0, 0)[0], 255);
    }

    #[test]
    fn flatten_removes_transparency() {
        let mut image = tall_source().into_rgba8();
        flatten(&mut image, [0, 0, 0]);
        assert_eq!(image.get_pixel(0, 0), &Rgba([100, 20, 20, 255]));
    }

    #[test]
    fn background_dds_has_the_expected_header() {
        let image = render(&tall_source(), BACKGROUND_SIZE, Fit::Cover, None);
        let bytes = to_bc7_dds(&image).unwrap();
        let dds = Dds::read(bytes.as_slice()).unwrap();
        assert_eq!((dds.get_width(), dds.get_height()), BACKGROUND_SIZE);
        assert_eq!(dds.get_dxgi_format(), Some(DxgiFormat::BC7_UNorm));
        // BC7 stores one byte per pixel; magic + header + DX10 header = 148.
        assert_eq!(bytes.len(), 148 + 3840 * 2160);
    }
}
