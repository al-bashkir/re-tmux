// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2026 Michael Grant <mgrant@grant.org>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
#![forbid(unsafe_code)]

//! The payloads of uploaded images (C: image-decode.c): base64, zlib, raw pixels and PNG.
//!
//! All results are RGBA, four bytes for a pixel. `limit` is the option image-size-limit; nothing
//! is allocated for a size that it refuses.

use std::io::Cursor;

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};

use crate::compat::b64::b64_pton;

/// libpng refuses a wider or higher image (`PNG_USER_WIDTH_MAX`).
const PNG_MAX_SIDE: u32 = 1_000_000;

/// Decode a base64 payload. The padding may be missing.
#[cfg_attr(not(test), expect(dead_code))] // For the Kitty protocol.
pub fn image_base64_decode(data: &[u8], limit: u64) -> Option<Vec<u8>> {
    let padding = (4 - data.len() % 4) % 4;
    if padding == 3 {
        return None;
    }
    let needed = (data.len() as u64).checked_add(padding as u64)? / 4 * 3;
    if needed > limit || needed > i32::MAX as u64 {
        return None;
    }
    let mut copy = Vec::with_capacity(data.len() + padding);
    copy.extend_from_slice(data);
    copy.resize(data.len() + padding, b'=');
    b64_pton(&copy)
}

/// Decompress a zlib stream of exactly `expected` bytes. As C `uncompress`, bytes after the end of
/// the stream do not matter.
fn image_zlib_decode(data: &[u8], expected: u64, limit: u64) -> Option<Vec<u8>> {
    if expected == 0 || expected > limit || data.len() as u64 > limit {
        return None;
    }
    let expected = usize::try_from(expected).ok()?;
    decompress_to_vec_zlib_with_limit(data, expected)
        .ok()
        .filter(|out| out.len() == expected)
}

/// Decode raw RGB (`format` 24) or RGBA (32) pixels, compressed with zlib if `z`.
#[cfg_attr(not(test), expect(dead_code))] // For the Kitty protocol.
pub fn image_raw_decode(
    data: &[u8],
    limit: u64,
    format: u32,
    width: u32,
    height: u32,
    z: bool,
) -> Option<Vec<u8>> {
    let bytes = match format {
        24 => 3,
        32 => 4,
        _ => return None,
    };
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || data.len() as u64 > limit || pixels > limit / 4 {
        return None;
    }
    let expected = pixels * bytes;

    let inflated;
    let data = if z {
        inflated = image_zlib_decode(data, expected, limit)?;
        &inflated[..]
    } else if data.len() as u64 == expected {
        data
    } else {
        return None;
    };
    if format == 32 {
        return Some(data.to_vec());
    }
    let mut out = Vec::with_capacity(usize::try_from(pixels * 4).ok()?);
    for &[r, g, b] in data.as_chunks().0 {
        out.extend_from_slice(&[r, g, b, 255]);
    }
    Some(out)
}

/// Decode a PNG file, compressed with zlib to `expected` bytes if `z`. The result is that of the
/// simplified read of libpng: (pixels, width, height).
#[cfg_attr(not(test), expect(dead_code))] // For the Kitty protocol.
pub fn image_png_decode(
    data: &[u8],
    limit: u64,
    z: bool,
    expected: u64,
) -> Option<(Vec<u8>, u32, u32)> {
    if data.is_empty() || data.len() as u64 > limit {
        return None;
    }
    let inflated;
    let data = if z {
        inflated = image_zlib_decode(data, expected, limit)?;
        &inflated[..]
    } else {
        data
    };
    let file = png_as_libpng_reads(data)?;

    // The decoder is not ours: a panic in it must not stop the server.
    std::panic::catch_unwind(move || png_read(file, limit)).ok()?
}

/// A decoder of the file that `png_as_libpng_reads` made, after its header.
fn png_decoder(file: &[u8], limit: u64) -> Option<png::Reader<Cursor<&[u8]>>> {
    // The buffers of the decoder: rows of up to 8 bytes for a pixel.
    let bytes = usize::try_from(limit)
        .unwrap_or(usize::MAX)
        .saturating_mul(4)
        .saturating_add(1 << 20);
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(file), png::Limits { bytes });
    decoder.ignore_checksums(false);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    decoder.read_info().ok()
}

/// Decode the file that `png_as_libpng_reads` made.
fn png_read(mut file: Vec<u8>, limit: u64) -> Option<(Vec<u8>, u32, u32)> {
    let reader = png_decoder(&file, limit)?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if width == 0
        || height == 0
        || width > PNG_MAX_SIDE
        || height > PNG_MAX_SIDE
        || u64::from(width) * u64::from(height) > limit / 4
    {
        return None;
    }
    // The passes of the image (x, y of the first pixel, then the steps), one if not interlaced.
    let passes: &[(u32, u32, u32, u32)] = if info.interlaced {
        &ADAM7
    } else {
        &[(0, 0, 1, 1)]
    };
    let raw_size = passes
        .iter()
        .map(|&(x0, y0, dx, dy)| {
            let w = width.saturating_sub(x0).div_ceil(dx);
            let h = height.saturating_sub(y0).div_ceil(dy);
            if w == 0 {
                0
            } else {
                info.raw_row_length_from_width(w) as u64 * u64::from(h)
            }
        })
        .sum();
    let samples = PngSamples::new(info);
    // The image chunks after the one where libpng stops are not read.
    let end = png_idat_end(&file, raw_size)?;
    drop(reader);
    file.truncate(end);
    file.extend_from_slice(PNG_END);
    let mut reader = png_decoder(&file, limit)?;

    let mut buf = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    // Reads to the end of the last image chunk and checks it.
    reader.finish().ok()?;
    buf.truncate(frame.buffer_size());

    let out = samples.to_rgba8(buf, frame.color_type, frame.bit_depth)?;
    if out.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return None;
    }
    Some((out, width, height))
}

/// The passes of an interlaced image.
const ADAM7: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

/// The chunks of a PNG file: (type, the chunk, its data). The last one can be cut off.
fn png_chunks(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8], &[u8])> {
    let mut rest = data.get(8..).unwrap_or_default();
    std::iter::from_fn(move || {
        let (&[l0, l1, l2, l3, t0, t1, t2, t3], body) = rest.split_first_chunk()?;
        let length = u32::from_be_bytes([l0, l1, l2, l3]) as usize;
        let chunk = &rest[..rest.len().min(length.saturating_add(12))];
        rest = &rest[chunk.len()..];
        Some(([t0, t1, t2, t3], chunk, &body[..body.len().min(length)]))
    })
}

/// The end chunk of a PNG file.
const PNG_END: &[u8] = b"\0\0\0\0IEND\xae\x42\x60\x82";

/// The part of a PNG file that libpng uses, with an end chunk. The decoder is stricter about
/// the rest, so it must not see it: the chunks after the image data, the chunks that do not
/// change the pixels, a palette or a transparency of the wrong kind for the colour type, and
/// chunks about the colours that come after the palette. None for a palette that libpng refuses
/// and the decoder does not.
fn png_as_libpng_reads(data: &[u8]) -> Option<Vec<u8>> {
    /// The chunks that libpng knows and refuses before the header.
    const KNOWN: &[u8] = b"PLTEIDATtRNSgAMAcHRMsRGBiCCPsBITbKGDhISTpHYstIMEtEXtzTXtiTXteXIf\
cICPmDCVcLLIoFFspCALsCALsPLT";

    let mut colour_type = None;
    let mut seen_palette = false;
    let mut palette_colours = 0;
    let mut seen_transparency = false;
    let mut in_image = false;
    let mut out = Vec::with_capacity(data.len() + PNG_END.len());
    out.extend_from_slice(data.get(..8).unwrap_or(data));
    for (kind, chunk, body) in png_chunks(data) {
        if in_image && &kind != b"IDAT" {
            break;
        }
        if !kind.iter().all(u8::is_ascii_alphabetic)
            || colour_type.is_none() && KNOWN.as_chunks().0.contains(&kind)
        {
            return None;
        }
        let keep = match &kind {
            b"IHDR" => {
                colour_type = body.get(9).copied();
                true
            }
            b"IDAT" => {
                in_image = true;
                true
            }
            b"PLTE" => {
                let paletted = colour_type == Some(3);
                // A grey image has no palette, not even one to ignore.
                seen_palette |= matches!(colour_type, Some(2 | 3 | 6));
                // More than 256 colours stop the decoder with a panic.
                if body.is_empty()
                    || paletted && (body.len() > 768 || !body.len().is_multiple_of(3))
                {
                    return None;
                }
                palette_colours = body.len() / 3;
                paletted
            }
            // The first one of a right size counts; in a palette image it follows the palette.
            b"tRNS" if !seen_transparency => {
                seen_transparency = match colour_type {
                    Some(0) => body.len() == 2,
                    Some(2) => body.len() == 6,
                    Some(3) => (1..=palette_colours).contains(&body.len()),
                    _ => false,
                };
                seen_transparency
            }
            b"tRNS" => false,
            b"gAMA" | b"sRGB" | b"sBIT" => !seen_palette,
            // Another critical chunk (an upper case first letter) is an error.
            _ => kind[0].is_ascii_uppercase(),
        };
        if keep {
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(PNG_END);
    Some(out)
}

/// Where to stop to read the image data: after the chunk in which the zlib stream ends, or has
/// much more than the `size` bytes of the rows. None if the stream does not get there, which the
/// decoder does not check. As libpng, an error of the stream after more than `size` bytes only
/// ends the data.
fn png_idat_end(data: &[u8], size: u64) -> Option<usize> {
    let mut state = InflateState::new_boxed(DataFormat::Zlib);
    let mut out = [0; 4096];
    // What follows the rows is not inflated: it can be a thousand times the size of the file. The
    // decoder inflates only for the rows.
    let most = size.saturating_add(out.len() as u64);
    let mut total = 0;
    let mut end = 8;
    for (kind, chunk, mut input) in png_chunks(data) {
        end += chunk.len();
        if &kind != b"IDAT" {
            continue;
        }
        loop {
            let result = inflate(&mut state, input, &mut out, MZFlush::None);
            input = input.get(result.bytes_consumed..)?;
            total += result.bytes_written as u64;
            match result.status {
                Ok(MZStatus::StreamEnd) => return Some(end),
                _ if total > most => return Some(end),
                Ok(_) if result.bytes_written != 0 || !input.is_empty() => (),
                // The next chunk has the rest.
                Ok(_) | Err(MZError::Buf) => break,
                Err(_) => return (total > size).then_some(end),
            }
        }
    }
    None
}

/// The sRGB screen of libpng, and the file gamma of an sRGB file, times 100000.
const PNG_GAMMA_SRGB: f64 = 220000.0;
const PNG_GAMMA_SRGB_FILE: u32 = 45455;

/// How libpng turns the colour samples of a file into 8-bit sRGB. A file without gAMA or sRGB is
/// taken as sRGB, but as linear if it has 16 bits.
struct PngSamples {
    /// The file gamma times 100000.
    gamma: u32,
    /// The bits of a 16-bit sample that the gamma table of libpng does not use.
    shift: u32,
}

impl PngSamples {
    fn new(info: &png::Info<'_>) -> Self {
        let sixteen = info.bit_depth == png::BitDepth::Sixteen;
        let gamma = match info.gama_chunk {
            _ if info.srgb.is_some() => PNG_GAMMA_SRGB_FILE,
            Some(g) if g.into_scaled() != 0 && g.into_scaled() <= i32::MAX as u32 => {
                g.into_scaled()
            }
            _ if sixteen => 100000,
            _ => PNG_GAMMA_SRGB_FILE,
        };
        // sBIT: the significant bits of the colour samples; libpng uses at most 11 of them.
        let colours = match info.color_type {
            png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha => 1,
            _ => 3,
        };
        let bits = info
            .sbit
            .as_deref()
            .and_then(|sbit| sbit.get(..colours))
            .filter(|sbit| sbit.iter().all(|&b| (1..=16).contains(&b)))
            .and_then(|sbit| sbit.iter().copied().max());
        let shift = bits.map_or(0, |b| 16 - u32::from(b)).clamp(5, 8);
        Self { gamma, shift }
    }

    /// Does libpng correct the gamma, or is the file near enough to sRGB?
    fn significant(&self) -> bool {
        png_gamma_significant((f64::from(self.gamma) * PNG_GAMMA_SRGB / 100000.0 + 0.5).floor())
    }

    /// The exponent of the correction, times 100000.
    fn correction(&self) -> f64 {
        png_fixed(1e15 / f64::from(self.gamma) / PNG_GAMMA_SRGB)
    }

    /// The table for 8-bit samples.
    fn table8(&self) -> Vec<u8> {
        let correction = self.correction();
        let correct = png_gamma_significant(correction);
        (0..=255u8)
            .map(|v| {
                if !correct || v == 0 || v == 255 {
                    v
                } else {
                    let e = correction * 0.00001;
                    (255.0 * (f64::from(v) / 255.0).powf(e) + 0.5).floor() as u8
                }
            })
            .collect()
    }

    /// The table for 16-bit samples without their low `shift` bits.
    fn table16(&self) -> Vec<u8> {
        let size = 1usize << (16 - self.shift);
        // png_build_16to8_table: for each 8-bit result, the first input that is past it.
        let e = png_fixed(1e10 / self.correction()) * 0.00001;
        let max = size as u64 - 1;
        let mut table = Vec::with_capacity(size);
        for out in 0..255u8 {
            let v = f64::from(u32::from(out) * 257 + 128);
            let bound = (65535.0 * (v / 65535.0).powf(e) + 0.5).floor() as u64;
            let bound = ((bound * max + 32768) / 65535 + 1) as usize;
            if bound > table.len() {
                table.resize(bound.min(size), out);
            }
        }
        table.resize(size, 255);
        table
    }

    /// Make RGBA with 8 bits from the expanded output of the decoder, grey or RGB with alpha.
    fn to_rgba8(
        &self,
        mut buf: Vec<u8>,
        color: png::ColorType,
        depth: png::BitDepth,
    ) -> Option<Vec<u8>> {
        let grey = match color {
            png::ColorType::GrayscaleAlpha => true,
            png::ColorType::Rgba => false,
            _ => return None,
        };
        match depth {
            png::BitDepth::Eight => {
                if self.significant() {
                    let table = self.table8();
                    let channels = if grey { 2 } else { 4 };
                    for pixel in buf.chunks_exact_mut(channels) {
                        for v in &mut pixel[..channels - 1] {
                            *v = table[usize::from(*v)];
                        }
                    }
                }
                Some(if grey {
                    buf.as_chunks()
                        .0
                        .iter()
                        .flat_map(|&[g, a]| [g, g, g, a])
                        .collect()
                } else {
                    buf
                })
            }
            png::BitDepth::Sixteen => {
                // Without a correction each sample is scaled, with all of its bits.
                let table = self.significant().then(|| self.table16());
                let colour = |p: [u8; 2]| {
                    let v = u16::from_be_bytes(p);
                    table
                        .as_ref()
                        .map_or_else(|| scale16(v), |t| t[usize::from(v >> self.shift)])
                };
                let alpha = |p: [u8; 2]| scale16(u16::from_be_bytes(p));
                Some(if grey {
                    buf.as_chunks()
                        .0
                        .iter()
                        .flat_map(|&[g0, g1, a0, a1]| {
                            let g = colour([g0, g1]);
                            [g, g, g, alpha([a0, a1])]
                        })
                        .collect()
                } else {
                    buf.as_chunks()
                        .0
                        .iter()
                        .flat_map(|&[r0, r1, g0, g1, b0, b1, a0, a1]| {
                            [
                                colour([r0, r1]),
                                colour([g0, g1]),
                                colour([b0, b1]),
                                alpha([a0, a1]),
                            ]
                        })
                        .collect()
                })
            }
            _ => None,
        }
    }
}

/// A fixed point result of libpng: 0 if it does not fit.
fn png_fixed(v: f64) -> f64 {
    let v = (v + 0.5).floor();
    if v <= f64::from(i32::MAX) { v } else { 0.0 }
}

/// Is a gamma (times 100000) far enough from 1 for libpng to use it?
fn png_gamma_significant(gamma: f64) -> bool {
    !(95000.0..=105000.0).contains(&gamma)
}

/// A 16-bit sample as 8 bits, rounded as libpng does.
fn scale16(v: u16) -> u8 {
    ((u32::from(v) * 255 + 32895) >> 16) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    use miniz_oxide::deflate::compress_to_vec_zlib;
    use miniz_oxide::deflate::core::CompressorOxide;
    use miniz_oxide::deflate::stream::deflate;
    use miniz_oxide::inflate::TINFLStatus;

    const LIMIT: u64 = 1 << 20;

    #[test]
    fn base64() {
        let decode = |data: &[u8]| image_base64_decode(data, LIMIT);
        assert_eq!(decode(b"/wAA/w=="), Some(vec![255, 0, 0, 255]));
        assert_eq!(decode(b"/wAA/w"), Some(vec![255, 0, 0, 255]));
        assert_eq!(decode(b"    "), Some(Vec::new()));
        // The bits after the last byte must be zero.
        assert_eq!(decode(b"/z=="), None);
        assert_eq!(decode(b"/wAAA"), None);
        assert_eq!(decode(b"!!!!"), None);
        // The limit is for the size of the text, not for what it has.
        assert_eq!(image_base64_decode(b"AAAAAA==", 5), None);
        assert!(image_base64_decode(b"AAAAAA==", 6).is_some());
    }

    #[test]
    fn zlib_needs_the_exact_size_and_a_whole_stream() {
        let stream = compress_to_vec_zlib(b"abcdabcd", 6);
        let decode = |data: &[u8], size| image_zlib_decode(data, size, LIMIT);
        assert_eq!(decode(&stream, 8), Some(b"abcdabcd".to_vec()));
        assert_eq!(
            decode(&[&stream[..], b"more"].concat(), 8).map(|v| v.len()),
            Some(8)
        );
        assert_eq!(decode(&stream, 7), None);
        assert_eq!(decode(&stream, 9), None);
        assert_eq!(decode(&stream, 0), None);
        assert_eq!(decode(&stream[..stream.len() - 1], 8), None);
        let mut bad = stream.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(decode(&bad, 8), None);
        assert_eq!(image_zlib_decode(&stream, 8, 7), None);
    }

    #[test]
    fn raw_pixels() {
        let rgba = Some(vec![1, 2, 3, 255]);
        assert_eq!(image_raw_decode(&[1, 2, 3], LIMIT, 24, 1, 1, false), rgba);
        let z = compress_to_vec_zlib(&[1, 2, 3], 6);
        assert_eq!(image_raw_decode(&z, LIMIT, 24, 1, 1, true), rgba);
        assert_eq!(
            image_raw_decode(&[1, 2, 3, 4], LIMIT, 32, 1, 1, false),
            Some(vec![1, 2, 3, 4])
        );
        assert_eq!(
            image_raw_decode(&[1, 2, 3, 4], LIMIT, 24, 1, 1, false),
            None
        );
        assert_eq!(image_raw_decode(&[1, 2, 3], LIMIT, 8, 1, 1, false), None);
        assert_eq!(image_raw_decode(&[], LIMIT, 32, 0, 1, false), None);
        assert_eq!(image_raw_decode(&z, 16, 32, 5, 1, true), None);
        assert_eq!(
            image_raw_decode(&z, LIMIT, 32, u32::MAX, u32::MAX, true),
            None
        );
    }

    /// A PNG file of one row with the chunks `before` the image data.
    fn png_file(
        width: u32,
        color: png::ColorType,
        depth: png::BitDepth,
        before: &[([u8; 4], &[u8])],
        row: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, 1);
        encoder.set_color(color);
        encoder.set_depth(depth);
        let mut writer = encoder.write_header().unwrap();
        for &(kind, data) in before {
            writer
                .write_chunk(png::chunk::ChunkType(kind), data)
                .unwrap();
        }
        let data = compress_to_vec_zlib(&[&[0], row].concat(), 6);
        writer.write_chunk(png::chunk::IDAT, &data).unwrap();
        writer.finish().unwrap();
        out
    }

    fn png_pixels(data: &[u8]) -> Option<Vec<u8>> {
        image_png_decode(data, LIMIT, false, 0).map(|(pixels, ..)| pixels)
    }

    /// The expected values are those of the simplified read of libpng.
    #[test]
    fn png_samples_as_libpng() {
        use png::BitDepth::{Eight, Sixteen};
        use png::ColorType::{Grayscale, Rgb};

        // 16 bits without gAMA are linear; with sRGB they are only scaled.
        let row = [0, 100, 0x19, 0xa0, 0x80, 0, 0xff, 0xff];
        let grey = |values: [u8; 4]| values.iter().flat_map(|&v| [v, v, v, 255]).collect();
        let file = png_file(4, Grayscale, Sixteen, &[], &row);
        assert_eq!(png_pixels(&file), Some(grey([12, 89, 186, 255])));
        let file = png_file(4, Grayscale, Sixteen, &[(*b"sRGB", &[0])], &row);
        assert_eq!(png_pixels(&file), Some(grey([0, 26, 128, 255])));

        // gAMA of a linear file.
        let gama = 100000u32.to_be_bytes();
        let file = png_file(
            4,
            Grayscale,
            Eight,
            &[(*b"gAMA", &gama)],
            &[1, 100, 128, 255],
        );
        assert_eq!(png_pixels(&file), Some(grey([21, 167, 186, 255])));

        // tRNS gives the alpha, APNG chunks and a palette of an RGB image are not used.
        let file = png_file(
            2,
            Rgb,
            Eight,
            &[
                (*b"PLTE", &[1, 2]),
                (*b"tRNS", &[0, 1, 0, 2, 0, 3]),
                (*b"acTL", &[0; 8]),
            ],
            &[1, 2, 3, 4, 5, 6],
        );
        assert_eq!(png_pixels(&file), Some(vec![1, 2, 3, 0, 4, 5, 6, 255]));
    }

    /// The rows of a 1x1 image, then 64 MiB of zeros and no end of the stream. An inflate that
    /// reads to there refuses the file, so the pixel shows that nothing does.
    #[test]
    fn png_data_after_the_rows_is_not_read() {
        let mut compressor = CompressorOxide::default();
        compressor.set_format_and_level(DataFormat::Zlib, 6);
        let mut block = |input: &[u8]| {
            let mut out = vec![0; input.len() + 1024];
            let result = deflate(&mut compressor, input, &mut out, MZFlush::Full);
            assert_eq!(result.bytes_consumed, input.len());
            out.truncate(result.bytes_written);
            out
        };
        // A full flush ends on a byte and forgets the past, so the block can be repeated.
        let mut stream = block(&[0, 1, 2, 3, 4]);
        let zeros = block(&[0; 1 << 16]);
        for _ in 0..1024 {
            stream.extend_from_slice(&zeros);
        }

        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_chunk(png::chunk::IDAT, &stream).unwrap();
        writer.finish().unwrap();
        assert_eq!(png_pixels(&file), Some(vec![1, 2, 3, 4]));
    }

    /// The inflate of the other formats stops at the size that they need.
    #[test]
    fn zlib_stops_at_the_expected_size() {
        let stream = compress_to_vec_zlib(&[0; 1 << 20], 6);
        let error = decompress_to_vec_zlib_with_limit(&stream, 4).unwrap_err();
        assert_eq!(error.status, TINFLStatus::HasMoreOutput);
        assert_eq!(error.output.len(), 4);
        assert_eq!(image_zlib_decode(&stream, 4, LIMIT), None);
    }

    #[test]
    fn png_that_is_not_whole() {
        let file = png_file(
            1,
            png::ColorType::Rgba,
            png::BitDepth::Eight,
            &[],
            &[1, 2, 3, 4],
        );
        let pixels = Some(vec![1, 2, 3, 4]);
        assert_eq!(png_pixels(&file), pixels);
        // No end chunk is needed, but the image data with its CRC is.
        assert_eq!(png_pixels(&file[..file.len() - 12]), pixels);
        assert_eq!(png_pixels(&file[..file.len() - 13]), None);
        assert_eq!(
            png_pixels(&[&file[..file.len() - 12], b"junk"].concat()),
            pixels
        );
        for n in 0..file.len() - 12 {
            assert_eq!(png_pixels(&file[..n]), None, "{n}");
        }
        assert_eq!(image_png_decode(&file, 15, false, 0), None);
        let z = compress_to_vec_zlib(&file, 6);
        assert!(image_png_decode(&z, LIMIT, true, file.len() as u64).is_some());
        assert_eq!(image_png_decode(&z, LIMIT, true, 0), None);
    }

    /// Every byte of a file comes from a program: none of them makes the decoder panic.
    #[test]
    fn png_palette_that_is_wrong() {
        use png::ColorType::Indexed;
        let file = |palette: &[u8]| {
            png_file(
                1,
                Indexed,
                png::BitDepth::Eight,
                &[(*b"PLTE", palette)],
                &[0],
            )
        };
        assert_eq!(png_pixels(&file(&[7, 8, 9])), Some(vec![7, 8, 9, 255]));
        assert_eq!(png_pixels(&file(&[7; 771])), None);
        assert_eq!(png_pixels(&file(&[7; 4])), None);
        assert_eq!(png_pixels(&file(&[])), None);
    }
}
