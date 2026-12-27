//! PNG and JPEG pictures decoded to straight RGBA8 (top row first), for whatever reads an image's
//! pixels: textures on surfaces and the Displace modifier.

use crate::scene::{Image, ImageFormat};

/// The largest image side decoded.
const MAX_SIDE: usize = 8192;
/// The largest side of a JPEG its decoder takes.
const MAX_JPEG_SIDE: usize = 16384;
/// The most pixels decoded (64 M).
const MAX_PIXELS: usize = 64 * 1024 * 1024;

/// Decodes a PNG or JPEG image to straight RGBA8 (as stored, so sRGB for colour pictures) with
/// its size; `None` for other formats and damaged files.
pub fn decode_rgba8(image: &Image) -> Option<(usize, usize, Vec<u8>)> {
    match image.format {
        ImageFormat::Png => decode_png(&image.bytes),
        ImageFormat::Jpeg => decode_jpeg(&image.bytes),
        ImageFormat::Hdr => None,
    }
}

/// A WebP picture as a PNG of the same pixels, since a scene keeps PNG and JPEG pictures; `None` for
/// other formats, animations, damaged files and pictures larger than [`decode_rgba8`] takes.
pub fn webp_to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"RIFF") {
        return None;
    }
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (width, height) = decoder.dimensions();
    let (columns, rows) = (width as usize, height as usize);
    if decoder.is_animated() || columns == 0 || rows == 0 || columns > MAX_SIDE || rows > MAX_SIDE || columns.saturating_mul(rows) > MAX_PIXELS {
        return None;
    }
    let mut pixels = vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut pixels).ok()?;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(if decoder.has_alpha() { png::ColorType::Rgba } else { png::ColorType::Rgb });
    // The setting and filter that go together in this encoder for pictures: a large texture takes a moment.
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::FilterType::Paeth);
    encoder.write_header().ok()?.write_image_data(&pixels).ok()?;
    Some(out)
}

/// Why the pixels of a PNG or JPEG picture cannot be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreadable {
    /// Its bytes end too early or do not decode.
    Damaged,
    /// It has more pixels than [`decode_rgba8`] takes.
    TooManyPixels,
    /// A JPEG that is lossless, arithmetic coded, or not of 8 bits in one, three or four colours.
    OtherJpeg,
}

/// What keeps [`decode_rgba8`] from reading `image`, by its head and, when it has no more than `room`
/// pixels, by the pixels too, which `room` then has fewer of: reading those of a large picture takes a
/// moment.
pub fn unreadable(image: &Image, room: &mut usize) -> Option<Unreadable> {
    let size = match image.format {
        ImageFormat::Png => match png::Decoder::new(std::io::Cursor::new(image.bytes.as_slice())).read_info() {
            Ok(_) if png_is_cut(&image.bytes) => return Some(Unreadable::Damaged),
            Ok(reader) => (reader.info().width as usize, reader.info().height as usize),
            Err(_) => return Some(Unreadable::Damaged),
        },
        ImageFormat::Jpeg => match jpeg_frame(&image.bytes) {
            Some(frame) if !frame.is_read() => return Some(Unreadable::OtherJpeg),
            Some(frame) => (frame.width, frame.height),
            None => return Some(Unreadable::Damaged),
        },
        ImageFormat::Hdr => return None,
    };
    let (side, pixels) = (size.0.max(size.1), size.0.saturating_mul(size.1));
    let longest = if image.format == ImageFormat::Jpeg { MAX_JPEG_SIDE } else { MAX_SIDE };
    if pixels > MAX_PIXELS || side > longest {
        return Some(Unreadable::TooManyPixels);
    }
    let left = room.checked_sub(pixels)?;
    *room = left;
    decode_rgba8(image).is_none().then_some(Unreadable::Damaged)
}

/// What the head of a JPEG says of its picture.
struct JpegFrame {
    /// The marker of its start of frame: how it is coded.
    coding: u8,
    bits: u8,
    width: usize,
    height: usize,
    colours: u8,
}

impl JpegFrame {
    /// Baseline, extended sequential or progressive, Huffman coded.
    fn is_read(&self) -> bool {
        matches!(self.coding, 0xc0..=0xc2) && self.bits == 8 && matches!(self.colours, 1 | 3 | 4)
    }
}

/// The start of frame of a JPEG: after the first two bytes it is parts, each a marker, a length and
/// that many bytes.
fn jpeg_frame(bytes: &[u8]) -> Option<JpegFrame> {
    let mut rest = bytes.get(2..)?;
    loop {
        let [0xff, marker, after @ ..] = rest else { return None };
        // Fill bytes before a marker, and markers without a part.
        if matches!(marker, 0xff) {
            rest = rest.get(1..)?;
            continue;
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7) {
            rest = after;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([*after.first()?, *after.get(1)?]));
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let [_, _, bits, h1, h0, w1, w0, colours, ..] = after else { return None };
            let side = |high: &u8, low: &u8| usize::from(u16::from_be_bytes([*high, *low]));
            return Some(JpegFrame { coding: *marker, bits: *bits, width: side(w1, w0), height: side(h1, h0), colours: *colours });
        }
        // The pixels, or the end: no start of frame came before.
        if matches!(marker, 0xda | 0xd9) {
            return None;
        }
        rest = after.get(length.max(2)..)?;
    }
}

/// Whether a part of a PNG runs past the end of the file. After the signature it is parts: a length,
/// a name, that many bytes, and a checksum.
fn png_is_cut(bytes: &[u8]) -> bool {
    let mut rest = bytes.get(8..).unwrap_or_default();
    while let [a, b, c, d, part @ ..] = rest {
        if part.starts_with(b"IEND") {
            return false;
        }
        let length = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
        match part.get(length.saturating_add(8)..) {
            Some(next) => rest = next,
            None => return true,
        }
    }
    false
}

fn decode_png(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width as usize, reader.info().height as usize);
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || width.saturating_mul(height) > MAX_PIXELS {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let data = buffer.get(..frame.buffer_size())?;
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    Some((width, height, to_rgba(data, channels, width * height)?))
}

fn decode_jpeg(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut decoder = zune_jpeg::JpegDecoder::new(bytes);
    decoder.decode_headers().ok()?;
    let info = decoder.info()?;
    let (width, height) = (usize::from(info.width), usize::from(info.height));
    if width == 0 || height == 0 || width.saturating_mul(height) > MAX_PIXELS {
        return None;
    }
    let data = decoder.decode().ok()?;
    let channels = data.len() / (width * height);
    Some((width, height, to_rgba(&data, channels, width * height)?))
}

fn to_rgba(data: &[u8], channels: usize, pixels: usize) -> Option<Vec<u8>> {
    if !(1..=4).contains(&channels) || data.len() < pixels * channels {
        return None;
    }
    let mut out = Vec::with_capacity(pixels * 4);
    for pixel in data.chunks_exact(channels).take(pixels) {
        let at = |index: usize| pixel.get(index).copied().unwrap_or(255);
        out.extend(match channels {
            1 => [at(0), at(0), at(0), 255],
            2 => [at(0), at(0), at(0), at(1)],
            3 => [at(0), at(1), at(2), 255],
            _ => [at(0), at(1), at(2), at(3)],
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(format: ImageFormat, bytes: Vec<u8>) -> Image {
        Image { hash: String::new(), name: String::new(), format, bytes: std::sync::Arc::new(bytes) }
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let encoder = png::Encoder::new(&mut out, width, height);
        let pixels = vec![120; (width * height) as usize];
        assert!(encoder.write_header().and_then(|mut writer| writer.write_image_data(&pixels)).is_ok());
        out
    }

    /// The head of a JPEG up to its start of frame.
    fn jpeg(coding: u8, bits: u8, width: u16, height: u16, colours: u8) -> Vec<u8> {
        let mut out = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, coding, 0, 8 + 3 * colours, bits];
        out.extend(height.to_be_bytes());
        out.extend(width.to_be_bytes());
        out.push(colours);
        out.extend(vec![0; usize::from(colours) * 3]);
        out.extend([0xff, 0xd9]);
        out
    }

    #[test]
    fn a_picture_that_ends_too_early_is_damaged() {
        let whole = png(64, 64);
        assert_eq!(unreadable(&image(ImageFormat::Png, whole.clone()), &mut { MAX_PIXELS }), None);
        let cut = whole[..whole.len() - 20].to_vec();
        // Told by its parts, with no room to read its pixels.
        assert_eq!(unreadable(&image(ImageFormat::Png, cut), &mut 0), Some(Unreadable::Damaged));
        assert_eq!(unreadable(&image(ImageFormat::Png, b"no picture".to_vec()), &mut 0), Some(Unreadable::Damaged));
        assert_eq!(unreadable(&image(ImageFormat::Jpeg, vec![0xff, 0xd8, 0xff, 0xd9]), &mut 0), Some(Unreadable::Damaged));
        // A good head with nothing behind it: only the pixels tell.
        assert_eq!(unreadable(&image(ImageFormat::Jpeg, jpeg(0xc0, 8, 16, 16, 3)), &mut 256), Some(Unreadable::Damaged));
    }

    #[test]
    fn only_as_many_pixels_as_there_is_room_for_are_read() {
        let mut room = 5000;
        assert_eq!(unreadable(&image(ImageFormat::Png, png(64, 64)), &mut room), None);
        assert_eq!(room, 5000 - 64 * 64);
        // No room for these: its head alone is looked at.
        assert_eq!(unreadable(&image(ImageFormat::Jpeg, jpeg(0xc0, 8, 64, 64, 3)), &mut room), None);
        assert_eq!(room, 5000 - 64 * 64);
    }

    #[test]
    fn a_jpeg_of_another_kind_or_size_is_told_by_its_head() {
        let of = |bytes: Vec<u8>| unreadable(&image(ImageFormat::Jpeg, bytes), &mut 0);
        assert_eq!(of(jpeg(0xc3, 8, 16, 16, 3)), Some(Unreadable::OtherJpeg), "lossless");
        assert_eq!(of(jpeg(0xc9, 8, 16, 16, 3)), Some(Unreadable::OtherJpeg), "arithmetic coded");
        assert_eq!(of(jpeg(0xc1, 12, 16, 16, 3)), Some(Unreadable::OtherJpeg), "12 bits");
        assert_eq!(of(jpeg(0xc0, 8, 16, 16, 2)), Some(Unreadable::OtherJpeg), "two colours");
        assert_eq!(of(jpeg(0xc0, 8, 20_000, 16, 3)), Some(Unreadable::TooManyPixels));
        assert_eq!(of(jpeg(0xc2, 8, 9000, 9000, 3)), Some(Unreadable::TooManyPixels));
        assert_eq!(of(jpeg(0xc2, 8, 9000, 100, 1)), None);
    }
}
