//! Reading a site's one-time code QR code from a screenshot or image of it, on this device.
//! The picture is decoded with limits, in memory, and only the `otpauth://` link it holds
//! comes back; nothing of it is kept. The Mac app reads QR codes with macOS's own reader;
//! the Windows app, which has none, uses this.

use std::io::Cursor;

use anyhow::{Result, anyhow, bail};
use image::imageops::{FilterType, resize};
use image::{GrayImage, ImageReader, Limits, Luma};

/// The largest image file read: a full-size screenshot of a big display is far smaller.
pub const MAX_QR_IMAGE: usize = 64 * 1024 * 1024;

/// The most pixels a picture is enlarged to, to read a small code in it: a screenshot of a
/// display at 100%, where codes are smallest, enlarges three times well within it.
const MAX_ENLARGED: usize = 48_000_000;

/// The `otpauth://` link in a one-time code QR code in `image`, a PNG, JPEG, BMP, GIF or
/// WebP file such as a screenshot of a site's setup page; `None` if there's no such code in
/// it. Codes drawn light on dark, as some dark modes do, on a transparent background,
/// blurred by a display's scaling or small are read too. Fails only if `image` isn't a
/// picture it can read.
pub fn one_time_code_from_image(image: &[u8]) -> Result<Option<String>> {
    if image.len() > MAX_QR_IMAGE {
        bail!("That image is too big to read.");
    }
    let mut reader = ImageReader::new(Cursor::new(image))
        .with_guessed_format()
        .map_err(|_| anyhow!("That file isn't an image Keystead can read."))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let picture = reader
        .decode()
        .map_err(|_| anyhow!("That file isn't an image Keystead can read."))?
        .into_rgba8();
    let (width, height) = picture.dimensions();
    // Grey, as if on white: a transparent background reads as paper, not as black.
    let grey = GrayImage::from_fn(width, height, |x, y| {
        let [red, green, blue, alpha] = picture.get_pixel(x, y).0.map(u32::from);
        let luma = (red * 299 + green * 587 + blue * 114) / 1000;
        Luma([u8::try_from((luma * alpha + 255 * (255 - alpha)) / 255).unwrap_or(u8::MAX)])
    });
    drop(picture);
    // As it is; then in black and white, which reads edges a display's scaling blurred;
    // then enlarged smoothly, as it is and in black and white, for a code with squares
    // only two or three pixels across.
    if let Some(link) = find(&grey) {
        return Ok(Some(link));
    }
    if let Some(link) = find(&black_and_white(grey.clone())) {
        return Ok(Some(link));
    }
    let pixels = grey.as_raw().len();
    let Some(factor) = [3, 2]
        .into_iter()
        .find(|factor| pixels * factor * factor <= MAX_ENLARGED)
    else {
        return Ok(None);
    };
    let factor = u32::try_from(factor).unwrap_or(2);
    let enlarged = resize(
        &grey,
        width * factor,
        height * factor,
        FilterType::CatmullRom,
    );
    drop(grey);
    if let Some(link) = find(&enlarged) {
        return Ok(Some(link));
    }
    Ok(find(&black_and_white(enlarged)))
}

/// The link in the first one-time code QR code found, drawn dark on light or light on dark.
fn find(grey: &GrayImage) -> Option<String> {
    let (width, height) = (grey.width() as usize, grey.height() as usize);
    let pixels = grey.as_raw();
    for inverted in [false, true] {
        let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
            let value = pixels[y * width + x];
            if inverted { u8::MAX - value } else { value }
        });
        for grid in prepared.detect_grids() {
            let Ok((_, content)) = grid.decode() else {
                continue;
            };
            let content = content.trim();
            if content
                .get(..10)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("otpauth://"))
            {
                return Some(content.to_owned());
            }
        }
    }
    None
}

/// Black and white, split at the grey that best separates the picture's darks from its
/// lights (Otsu's method): a screenshot has little else.
fn black_and_white(mut grey: GrayImage) -> GrayImage {
    let mut counts = [0u64; 256];
    for pixel in grey.pixels() {
        counts[usize::from(pixel.0[0])] += 1;
    }
    let total: u64 = counts.iter().sum();
    let sum: u64 = counts
        .iter()
        .zip(0u64..)
        .map(|(count, level)| count * level)
        .sum();
    let (mut below, mut below_sum, mut best, mut split) = (0u64, 0u64, 0f64, 128u8);
    for (level, count) in (0u8..=u8::MAX).zip(counts) {
        below += count;
        below_sum += u64::from(level) * count;
        let above = total - below;
        if below == 0 || above == 0 {
            continue;
        }
        let gap = below_sum as f64 / below as f64 - (sum - below_sum) as f64 / above as f64;
        let between = below as f64 * above as f64 * gap * gap;
        if between > best {
            best = between;
            split = level;
        }
    }
    for pixel in grey.pixels_mut() {
        pixel.0[0] = if pixel.0[0] > split { u8::MAX } else { 0 };
    }
    grey
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};

    const LINK: &str =
        "otpauth://totp/Example:sam@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example";

    /// `text` as a QR code, `module` pixels to a square, with the usual four-square margin.
    fn code(text: &str, module: u32) -> GrayImage {
        let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
        let width = u32::try_from(code.width()).unwrap();
        let colors = code.to_colors();
        let side = (width + 8) * module;
        GrayImage::from_fn(side, side, |x, y| {
            let (column, row) = (x / module, y / module);
            let dark = (4..width + 4).contains(&column)
                && (4..width + 4).contains(&row)
                && colors[((row - 4) * width + column - 4) as usize] == qrcode::Color::Dark;
            Luma([if dark { 0 } else { 255 }])
        })
    }

    fn png(image: &GrayImage) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn reads_a_plain_code() {
        assert_eq!(
            one_time_code_from_image(&png(&code(LINK, 4)))
                .unwrap()
                .as_deref(),
            Some(LINK)
        );
    }

    #[test]
    fn reads_a_code_in_a_bigger_screenshot_scaled_by_a_display() {
        // As a page shows it on a 150% display: smoothed, in the middle of other things.
        let small = code(LINK, 3);
        let side = small.width() * 3 / 2;
        let scaled = resize(&small, side, side, FilterType::Triangle);
        let mut page = GrayImage::from_pixel(1400, 900, Luma([246]));
        for x in 40..1360 {
            for y in (60..90).chain(700..720) {
                page.put_pixel(x, y, Luma([90]));
            }
        }
        image::imageops::overlay(&mut page, &scaled, 500, 200);
        assert_eq!(
            one_time_code_from_image(&png(&page)).unwrap().as_deref(),
            Some(LINK)
        );
    }

    #[test]
    fn reads_a_code_blurred_by_scaling() {
        // Square edges smoothed over several pixels, as enlarging a small picture does.
        let tiny = code(LINK, 1);
        let blurred = resize(
            &tiny,
            tiny.width() * 6,
            tiny.height() * 6,
            FilterType::CatmullRom,
        );
        assert_eq!(
            one_time_code_from_image(&png(&blurred)).unwrap().as_deref(),
            Some(LINK)
        );
    }

    #[test]
    fn reads_a_small_code() {
        // Two and a half pixels to a square, smoothed: a long link on a display at 100%.
        let tiny = code(LINK, 1);
        let side = tiny.width() * 5 / 2;
        let small = resize(&tiny, side, side, FilterType::Triangle);
        let mut page = GrayImage::from_pixel(side + 300, side + 200, Luma([250]));
        image::imageops::overlay(&mut page, &small, 150, 100);
        assert_eq!(
            one_time_code_from_image(&png(&page)).unwrap().as_deref(),
            Some(LINK)
        );
    }

    #[test]
    fn reads_a_code_drawn_light_on_dark() {
        let mut dark = code(LINK, 4);
        image::imageops::invert(&mut dark);
        let mut page = GrayImage::from_pixel(dark.width() + 200, dark.height() + 200, Luma([32]));
        image::imageops::overlay(&mut page, &dark, 100, 100);
        assert_eq!(
            one_time_code_from_image(&png(&page)).unwrap().as_deref(),
            Some(LINK)
        );
    }

    #[test]
    fn reads_a_code_on_a_transparent_background() {
        let grey = code(LINK, 4);
        let clear = RgbaImage::from_fn(grey.width(), grey.height(), |x, y| {
            if grey.get_pixel(x, y).0[0] == 0 {
                Rgba([0, 0, 0, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let mut bytes = Cursor::new(Vec::new());
        clear.write_to(&mut bytes, ImageFormat::Png).unwrap();
        assert_eq!(
            one_time_code_from_image(bytes.get_ref())
                .unwrap()
                .as_deref(),
            Some(LINK)
        );
    }

    #[test]
    fn reads_a_jpeg() {
        let rgb = image::DynamicImage::ImageLuma8(code(LINK, 5)).into_rgb8();
        let mut bytes = Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 70)
            .encode_image(&rgb)
            .unwrap();
        assert_eq!(
            one_time_code_from_image(bytes.get_ref())
                .unwrap()
                .as_deref(),
            Some(LINK)
        );
    }

    #[test]
    fn leaves_out_other_codes_and_pictures_without_one() {
        // A QR code for a web page isn't a one-time code setup.
        assert_eq!(
            one_time_code_from_image(&png(&code("https://example.com/setup", 4))).unwrap(),
            None
        );
        assert_eq!(
            one_time_code_from_image(&png(&GrayImage::from_pixel(300, 200, Luma([255])))).unwrap(),
            None
        );
    }

    #[test]
    fn says_when_it_isnt_a_picture() {
        let error = one_time_code_from_image(b"not an image").unwrap_err();
        assert_eq!(
            error.to_string(),
            "That file isn't an image Keystead can read."
        );
    }
}
