//! Truevision TGA pictures (`.tga`), as models from games bring their textures: read and written
//! again as PNG, since a scene keeps PNG and JPEG pictures. Written from the published file format,
//! version 2.0: true colour, grey and colour-mapped pictures, plain or run-length encoded.

/// The largest side read.
const MAX_SIDE: usize = 8192;
const HEADER: usize = 18;

/// A TGA picture as a PNG of the same pixels; `None` for anything else, damaged pictures and
/// larger ones. The format has no signature: the head has to make sense as one.
pub fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let (width, height, alpha, pixels) = decode(bytes)?;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    encoder.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::FilterType::Paeth);
    encoder.write_header().ok()?.write_image_data(&pixels).ok()?;
    Some(out)
}

/// The width, the height, whether there is alpha, and the pixels (top row first, three or four
/// bytes each).
fn decode(bytes: &[u8]) -> Option<(usize, usize, bool, Vec<u8>)> {
    let byte = |at: usize| bytes.get(at).map(|value| usize::from(*value));
    let short = |at: usize| Some(byte(at)? | byte(at + 1)? << 8);
    let (id, mapped, kind) = (byte(0)?, byte(1)?, byte(2)?);
    let (first, length, entry) = (short(3)?, short(5)?, byte(7)?);
    let (width, height, depth, flags) = (short(12)?, short(14)?, byte(16)?, byte(17)?);
    let (runs, kind) = (kind & 8 != 0, kind & !8);
    let fits = match (kind, mapped) {
        (1, 1) => depth == 8 && matches!(entry, 15 | 16 | 24 | 32),
        (2, 0 | 1) => matches!(depth, 15 | 16 | 24 | 32),
        (3, 0 | 1) => depth == 8,
        _ => false,
    };
    // Bits 6 and 7 are kept free, or say the rows are interleaved, which nothing writes.
    if !fits || flags & 0xc0 != 0 || width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    let map_size = if mapped == 1 { length * entry.div_ceil(8) } else { 0 };
    let map = bytes.get(HEADER + id..HEADER + id + map_size)?;
    let mut rest = bytes.get(HEADER + id + map_size..)?;
    let size = depth.div_ceil(8);
    let wanted = width * height * size;
    let mut stored = Vec::new();
    if runs {
        // A run cannot give more than 128 pixels for the bytes of one and its count.
        if rest.len().saturating_mul(128) < wanted {
            return None;
        }
        while stored.len() < wanted {
            let (count, after) = rest.split_first()?;
            let pixels = usize::from(count & 0x7f) + 1;
            if count & 0x80 != 0 {
                let pixel = after.get(..size)?;
                (0..pixels).for_each(|_| stored.extend_from_slice(pixel));
                rest = after.get(size..)?;
            } else {
                stored.extend_from_slice(after.get(..pixels * size)?);
                rest = after.get(pixels * size..)?;
            }
        }
        stored.truncate(wanted);
    } else {
        stored.extend_from_slice(rest.get(..wanted)?);
    }
    // The bits of alpha a pixel says it has; of the colour map's entries when there is one.
    let bits = if kind == 1 { entry } else { depth };
    let alpha = flags & 15 != 0 && matches!(bits, 16 | 32) || kind == 1 && entry == 32;
    let mut pixels = Vec::with_capacity(width * height * if alpha { 4 } else { 3 });
    for row in 0..height {
        // The first row is the bottom one unless bit 5 says otherwise, and bit 4 turns the rows round.
        let from = if flags & 0x20 != 0 { row } else { height - 1 - row };
        let line = stored.get(from * width * size..(from + 1) * width * size)?;
        for column in 0..width {
            let at = if flags & 0x10 != 0 { width - 1 - column } else { column };
            let pixel = line.get(at * size..(at + 1) * size)?;
            let pixel = if kind == 1 {
                let size = entry.div_ceil(8);
                let slot = usize::from(*pixel.first()?).checked_sub(first)?;
                map.get(slot * size..(slot + 1) * size)?
            } else {
                pixel
            };
            let [r, g, b, a] = colour(pixel)?;
            pixels.extend_from_slice(&[r, g, b]);
            if alpha {
                pixels.push(a);
            }
        }
    }
    Some((width, height, alpha, pixels))
}

/// A stored colour (blue first) as red, green, blue and alpha.
fn colour(stored: &[u8]) -> Option<[u8; 4]> {
    Some(match *stored {
        [grey] => [grey, grey, grey, 255],
        [low, high] => {
            let value = u16::from_le_bytes([low, high]);
            let five = |shift: u16| {
                let level = (value >> shift & 31) as u8;
                level << 3 | level >> 2
            };
            [five(10), five(5), five(0), if value & 0x8000 != 0 { 255 } else { 0 }]
        }
        [b, g, r] => [r, g, b, 255],
        [b, g, r, a] => [r, g, b, a],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(kind: u8, width: u8, height: u8, depth: u8, flags: u8) -> Vec<u8> {
        let mut out = vec![0, 0, kind];
        out.extend([0; 9]);
        out.extend([width, 0, height, 0, depth, flags]);
        out
    }

    #[test]
    fn a_plain_picture_comes_bottom_row_first_and_blue_first() {
        let mut bytes = head(2, 2, 2, 24, 0);
        bytes.extend([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(decode(&bytes), Some((2, 2, false, vec![9, 8, 7, 12, 11, 10, 3, 2, 1, 6, 5, 4])));
        assert!(to_png(&bytes).unwrap().starts_with(b"\x89PNG"));
        // Cut short, it is no picture.
        assert_eq!(decode(&bytes[..bytes.len() - 1]), None);
    }

    #[test]
    fn runs_and_alpha_are_read_top_row_first() {
        let mut bytes = head(10, 3, 1, 32, 0x28);
        // Two of one colour, then one of its own.
        bytes.extend([0x81, 10, 20, 30, 128, 0x00, 1, 2, 3, 255]);
        assert_eq!(decode(&bytes), Some((3, 1, true, vec![30, 20, 10, 128, 30, 20, 10, 128, 3, 2, 1, 255])));
        // A count that promises more than there is.
        let mut bytes = head(10, 200, 200, 32, 0x28);
        bytes.extend([0xff, 1, 2, 3, 4]);
        assert_eq!(decode(&bytes), None);
    }

    #[test]
    fn grey_and_colour_mapped_pictures_are_read() {
        let mut bytes = head(3, 2, 1, 8, 0x20);
        bytes.extend([7, 200]);
        assert_eq!(decode(&bytes), Some((2, 1, false, vec![7, 7, 7, 200, 200, 200])));
        // Two entries of 24 bits, from number 5.
        let mut bytes = vec![0, 1, 1, 5, 0, 2, 0, 24, 0, 0, 0, 0, 2, 0, 1, 0, 8, 0x20];
        bytes.extend([1, 2, 3, 4, 5, 6, 6, 5]);
        assert_eq!(decode(&bytes), Some((2, 1, false, vec![6, 5, 4, 3, 2, 1])));
        // An index before the first entry is no colour.
        let last = bytes.len() - 1;
        bytes[last] = 4;
        assert_eq!(decode(&bytes), None);
    }

    #[test]
    fn other_formats_are_no_tga() {
        assert_eq!(to_png(b"\x89PNG\r\n\x1a\n and more than eighteen bytes"), None);
        assert_eq!(to_png(b"\xff\xd8\xff\xe0 and more than eighteen bytes"), None);
        assert_eq!(to_png(b"BM and more than eighteen bytes of a picture"), None);
        assert_eq!(to_png(b""), None);
    }
}
