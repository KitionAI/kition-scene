//! OpenEXR pictures (`.exr`), the usual files of world images and of maps kept in floating point:
//! read and written again as Radiance `.hdr`, since a scene keeps PNG, JPEG and HDR pictures. That
//! keeps the range and one part in 256 of each pixel's brightest channel; what is below zero and
//! any alpha is let go.

use std::borrow::Cow;
use std::io::Cursor;

use exr::meta::MetaData;
use exr::prelude::{AnyChannels, FlatSamples, Layer, ReadChannels, ReadLayers, read};

/// The largest file read (floating point pixels without compression take a lot more room than the
/// scene keeps them in).
pub const MAX_BYTES: usize = 512 * 1024 * 1024;
/// The largest side read.
const MAX_SIDE: usize = 16384;
/// The most values read, over all channels of all parts.
const MAX_VALUES: usize = 256 * 1024 * 1024;

/// Whether `bytes` begin as an OpenEXR file does.
pub fn is_exr(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01])
}

/// An OpenEXR picture as a Radiance file of the same light; `None` for anything else, damaged
/// pictures and larger ones.
pub fn to_hdr(bytes: &[u8]) -> Option<Vec<u8>> {
    let (width, height, pixels) = decode(bytes)?;
    Some(crate::hdr::encode(width, height, &pixels))
}

/// The first part with red, green and blue, or else the first with one grey channel.
fn decode(bytes: &[u8]) -> Option<crate::hdr::Decoded> {
    if !is_exr(bytes) || bytes.len() > MAX_BYTES {
        return None;
    }
    // Sizes are a claim of the file until its pixels are read: looked at before room is made.
    let meta = MetaData::read_from_buffered(Cursor::new(bytes), false).ok()?;
    let mut values = 0usize;
    for header in &meta.headers {
        let (width, height) = (header.layer_size.0, header.layer_size.1);
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }
        values = values.saturating_add(width.saturating_mul(height).saturating_mul(header.channels.list.len()));
    }
    if values > MAX_VALUES {
        return None;
    }
    let bytes = whole_table(bytes, &meta)?;
    let reader = read().no_deep_data().largest_resolution_level().all_channels().all_layers().all_attributes();
    let image = reader.from_buffered(Cursor::new(bytes.as_ref())).ok()?;
    let parts = &image.layer_data;
    let (part, [red, green, blue]) =
        parts.iter().find_map(|part| Some((part, colours(part)?))).or_else(|| parts.iter().find_map(|part| Some((part, [grey(part)?; 3]))))?;
    let (width, height) = (part.size.0, part.size.1);
    let count = width.checked_mul(height)?;
    if [red, green, blue].iter().any(|samples| samples.len() != count) {
        return None;
    }
    let light = |samples: &FlatSamples, index: usize| {
        let value = samples.value_by_flat_index(index).to_f32();
        if value.is_finite() { value.max(0.0) } else { 0.0 }
    };
    let pixels = (0..count).map(|index| [light(red, index), light(green, index), light(blue, index)]).collect();
    Some((width, height, pixels))
}

/// The file with the places of its blocks. A program that writes a file from front to back leaves
/// the table of them empty; the blocks follow it one after another, each with its size.
fn whole_table<'a>(bytes: &'a [u8], meta: &MetaData) -> Option<Cow<'a, [u8]>> {
    let [header] = meta.headers.as_slice() else { return Some(Cow::Borrowed(bytes)) };
    // The attributes from the ninth byte, each a name, a type, a size and that many bytes; an
    // empty name ends them.
    let mut table = 8;
    while *bytes.get(table)? != 0 {
        for _ in 0..2 {
            table += bytes.get(table..)?.iter().position(|byte| *byte == 0)? + 1;
        }
        let size = u32::from_le_bytes(*bytes.get(table..)?.first_chunk()?);
        table = table.checked_add(4)?.checked_add(size as usize)?;
    }
    table += 1;
    let blocks = table.checked_add(header.chunk_count.checked_mul(8)?)?;
    if bytes.get(table..blocks)?.as_chunks::<8>().0.iter().all(|place| *place != [0; 8]) {
        return Some(Cow::Borrowed(bytes));
    }
    // Before a block's size stand its first row, or its tile's column, row and two levels.
    let place = if header.blocks.has_tiles() { 16 } else { 4 };
    let mut whole = bytes.to_vec();
    let mut at = blocks;
    for entry in whole.get_mut(table..blocks)?.as_chunks_mut::<8>().0 {
        *entry = (at as u64).to_le_bytes();
        let size = u32::from_le_bytes(*bytes.get(at.checked_add(place)?..)?.first_chunk()?);
        at = at.checked_add(place + 4)?.checked_add(size as usize)?;
    }
    Some(Cow::Owned(whole))
}

type Part = Layer<AnyChannels<FlatSamples>>;

/// The channel called `name`, on its own or as the last part of a longer name ("Combined.R").
fn channel<'a>(part: &'a Part, name: &str) -> Option<&'a FlatSamples> {
    let channels = &part.channel_data.list;
    let named = |whole: bool| {
        channels.iter().find(|channel| {
            let full = channel.name.to_string();
            if whole { full.eq_ignore_ascii_case(name) } else { full.rsplit('.').next().is_some_and(|last| last.eq_ignore_ascii_case(name)) }
        })
    };
    named(true).or_else(|| named(false)).map(|channel| &channel.sample_data)
}

fn colours(part: &Part) -> Option<[&FlatSamples; 3]> {
    Some([channel(part, "R")?, channel(part, "G")?, channel(part, "B")?])
}

fn grey(part: &Part) -> Option<&FlatSamples> {
    let only = || part.channel_data.list.first().filter(|_| part.channel_data.list.len() == 1).map(|channel| &channel.sample_data);
    channel(part, "Y").or_else(only)
}

#[cfg(test)]
mod tests {
    use exr::prelude::{AnyChannel, Encoding, Image, LayerAttributes, SmallVec, WritableImage, f16};

    use super::*;

    /// A file of one part with these channels, each `width` by `height`.
    fn file(encoding: Encoding, size: (usize, usize), channels: Vec<(&str, FlatSamples)>) -> Vec<u8> {
        let list: SmallVec<_> = channels.into_iter().map(|(name, samples)| AnyChannel::new(name, samples)).collect();
        let layer = Layer::new(size, LayerAttributes::default(), encoding, AnyChannels::sort(list));
        let image = Image::from_layer(layer);
        let mut out = Cursor::new(Vec::new());
        image.write().non_parallel().to_buffered(&mut out).unwrap();
        out.into_inner()
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        let room = b[0].max(b[1]).max(b[2]) / 128.0 + 1e-6;
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= room)
    }

    #[test]
    fn every_way_of_packing_gives_the_same_light() {
        let (width, height) = (19, 40);
        let of = |scale: f32| -> Vec<f32> { (0..width * height).map(|at| scale * (1.0 + (at % 7) as f32 + (at / width) as f32)).collect() };
        let (red, green, blue) = (of(0.01), of(1.0), of(3.5));
        for encoding in [Encoding::UNCOMPRESSED, Encoding::FAST_LOSSLESS, Encoding::SMALL_LOSSLESS, Encoding::SMALL_FAST_LOSSLESS] {
            let halves = |values: &[f32]| FlatSamples::F16(values.iter().map(|value| f16::from_f32(*value)).collect());
            for channels in [
                vec![("R", FlatSamples::F32(red.clone())), ("G", FlatSamples::F32(green.clone())), ("B", FlatSamples::F32(blue.clone()))],
                vec![("View.R", halves(&red)), ("View.G", halves(&green)), ("View.B", halves(&blue)), ("View.A", halves(&red))],
            ] {
                let bytes = file(encoding, (width, height), channels);
                let (wide, high, pixels) = crate::hdr::decode(&to_hdr(&bytes).unwrap()).unwrap();
                assert_eq!((wide, high), (width, height));
                for (index, pixel) in pixels.iter().enumerate() {
                    let light = [red[index], green[index], blue[index]];
                    assert!(near(*pixel, light), "{index}: {pixel:?} {light:?}");
                }
            }
        }
    }

    #[test]
    fn a_file_without_the_places_of_its_blocks_is_read_all_the_same() {
        let values: Vec<f32> = (0..20 * 50).map(|at| (at % 9) as f32).collect();
        for encoding in [Encoding::UNCOMPRESSED, Encoding::SMALL_LOSSLESS] {
            let bytes = file(encoding, (20, 50), vec![("Y", FlatSamples::F32(values.clone()))]);
            let meta = MetaData::read_from_buffered(Cursor::new(&bytes), false).unwrap();
            // The table of places is all that names the first block's place.
            let blocks = meta.headers[0].chunk_count;
            let first = (0..bytes.len() - 8 * blocks).find(|at| {
                let of = |entry: usize| u64::from_le_bytes(bytes[at + entry * 8..][..8].try_into().unwrap());
                of(0) == (at + blocks * 8) as u64 && (1..blocks).all(|entry| of(entry) > of(entry - 1))
            });
            let mut without = bytes.clone();
            without[first.unwrap()..][..8 * blocks].fill(0);
            assert_eq!(decode(&without), decode(&bytes));
            assert!(decode(&without).is_some());
        }
    }

    #[test]
    fn a_single_channel_is_grey_and_what_is_below_zero_is_none() {
        let bytes = file(Encoding::UNCOMPRESSED, (2, 2), vec![("Z", FlatSamples::F32(vec![-1.0, 0.0, 2.0, f32::NAN]))]);
        let (_, _, pixels) = decode(&bytes).unwrap();
        assert_eq!(pixels, [[0.0; 3], [0.0; 3], [2.0; 3], [0.0; 3]]);
        let two = |name| (name, FlatSamples::F32(vec![1.0; 4]));
        assert!(decode(&file(Encoding::UNCOMPRESSED, (2, 2), vec![two("U"), two("V")])).is_none(), "no colour to show");
    }

    #[test]
    fn damaged_files_are_refused() {
        let bytes = file(Encoding::SMALL_FAST_LOSSLESS, (9, 9), vec![("Y", FlatSamples::F32((0..81).map(|at| at as f32).collect()))]);
        assert!(to_hdr(&bytes).is_some());
        for cut in 0..bytes.len() {
            assert!(to_hdr(&bytes[..cut]).is_none(), "{cut} of {}", bytes.len());
        }
        // A byte changed anywhere may change the light; it stops nothing.
        for at in 0..bytes.len() {
            let mut damaged = bytes.clone();
            damaged[at] ^= 0xff;
            let _ = to_hdr(&damaged);
        }
        assert!(to_hdr(b"\x89PNG\r\n\x1a\n").is_none());
    }
}
