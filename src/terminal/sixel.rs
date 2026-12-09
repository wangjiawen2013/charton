//! A DEC Sixel encoder.
//!
//! Sixel paints an image in bands six pixels tall. For one colour and one band,
//! every column is a single character whose six bits say which of the six rows
//! that colour paints, and a run of equal characters collapses to
//! `!<count><char>`, so flat areas cost a few bytes. Painting goes colour by
//! colour, which is why the image is reduced to a palette of at most 256
//! entries first.
//!
//! The encoder is fed an RGBA buffer that the caller has already fitted to the
//! terminal, and it keeps transparency: with background mode `1` a pixel that
//! no colour paints is left exactly as the terminal found it.

use std::collections::HashMap;
use std::fmt::Write as _;

/// The most colours a sixel palette holds, i.e. the most colour registers a
/// terminal is required to provide.
const MAX_COLORS: usize = 256;

/// A pixel at least this opaque is painted; a fainter one is left to the
/// terminal, because sixel has no alpha channel of its own.
const OPAQUE: u8 = 128;

/// Encode an RGBA buffer as a sixel sequence.
///
/// `rgba` holds `width * height` pixels, four bytes each, and the result is a
/// complete DCS string, introducer and terminator included.
pub(crate) fn encode(rgba: &[u8], width: usize, height: usize) -> String {
    let mut histogram: HashMap<u32, u32> = HashMap::new();
    for pixel in rgba.as_chunks::<4>().0 {
        if pixel[3] >= OPAQUE {
            *histogram.entry(packed(pixel)).or_insert(0) += 1;
        }
    }

    let palette = palette(&histogram);
    let mut out = String::with_capacity(width * height / 8 + palette.len() * 12 + 32);
    // `0;1;0` is: no macro, transparent background, square pixels.
    out.push_str("\x1bP0;1;0q");
    let _ = write!(out, "\"1;1;{width};{height}");
    for (index, [r, g, b]) in palette.iter().enumerate() {
        let _ = write!(
            out,
            "#{index};2;{};{};{}",
            percent(*r),
            percent(*g),
            percent(*b)
        );
    }

    paint(&mut out, rgba, width, height, &palette);
    out.push_str("\x1b\\");
    out
}

/// Paint the image colour by colour, band by band.
fn paint(out: &mut String, rgba: &[u8], width: usize, height: usize, palette: &[[u8; 3]]) {
    let index = indices(rgba, palette);
    // One byte of column mask per colour, reused for every band.
    let mut masks = vec![0u8; palette.len() * width];
    let mut used = vec![false; palette.len()];

    for band in (0..height).step_by(6) {
        masks.fill(0);
        used.fill(false);
        for row in 0..6 {
            let y = band + row;
            if y >= height {
                break;
            }
            for x in 0..width {
                let Some(color) = index[y * width + x] else {
                    continue;
                };
                masks[color as usize * width + x] |= 1 << row;
                used[color as usize] = true;
            }
        }

        let mut first = true;
        for (color, painted) in used.iter().enumerate() {
            if !painted {
                continue;
            }
            // `$` returns to the first column without advancing the band.
            if !first {
                out.push('$');
            }
            first = false;
            let _ = write!(out, "#{color}");
            push_runs(out, &masks[color * width..(color + 1) * width]);
        }
        // `-` starts the next band.
        if band + 6 < height {
            out.push('-');
        }
    }
}

/// Append one band's columns as run-length encoded sixel characters.
fn push_runs(out: &mut String, columns: &[u8]) {
    // A column that paints nothing is `?`, which changes nothing on screen, so
    // trailing blanks are left out rather than sent.
    let width = columns
        .iter()
        .rposition(|mask| *mask != 0)
        .map_or(0, |last| last + 1);

    let mut x = 0;
    while x < width {
        let mask = columns[x];
        let mut run = 1;
        while x + run < width && columns[x + run] == mask {
            run += 1;
        }
        let sixel = char::from(mask + 63);
        if run > 3 {
            let _ = write!(out, "!{run}{sixel}");
        } else {
            out.extend(std::iter::repeat_n(sixel, run));
        }
        x += run;
    }
}

/// The palette index of every pixel, or `None` where nothing is painted.
fn indices(rgba: &[u8], palette: &[[u8; 3]]) -> Vec<Option<u8>> {
    let mut nearest: HashMap<u32, u8> = HashMap::new();
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| {
            if pixel[3] < OPAQUE {
                return None;
            }
            let key = packed(pixel);
            // Antialiasing puts thousands of pixels on a few hundred distinct
            // colours, so each distinct colour is matched once.
            let slot = *nearest
                .entry(key)
                .or_insert_with(|| closest(palette, key) as u8);
            Some(slot)
        })
        .collect()
}

/// The palette entry closest to `key` in plain RGB distance.
///
/// The image has already been quantized to at most 256 entries, so a linear
/// scan over the palette is cheaper than any index would be.
fn closest(palette: &[[u8; 3]], key: u32) -> usize {
    let [r, g, b] = unpack(key);
    let mut best = 0;
    let mut best_distance = u32::MAX;
    for (i, [pr, pg, pb]) in palette.iter().enumerate() {
        let dr = i32::from(r) - i32::from(*pr);
        let dg = i32::from(g) - i32::from(*pg);
        let db = i32::from(b) - i32::from(*pb);
        let distance = (dr * dr + dg * dg + db * db) as u32;
        if distance < best_distance {
            best = i;
            best_distance = distance;
        }
    }
    best
}

/// Reduce the histogram to at most [`MAX_COLORS`] colours.
///
/// A chart has few enough distinct colours that the exact set usually fits; when
/// it does not — a gradient, a photograph — the colours are cut into boxes and
/// each box becomes its weighted average.
fn palette(histogram: &HashMap<u32, u32>) -> Vec<[u8; 3]> {
    if histogram.is_empty() {
        // A fully transparent image still needs a palette for the header.
        return vec![[0, 0, 0]];
    }
    if histogram.len() <= MAX_COLORS {
        let mut keys: Vec<u32> = histogram.keys().copied().collect();
        // Sorted, so the same image always encodes to the same bytes.
        keys.sort_unstable();
        return keys.into_iter().map(unpack).collect();
    }
    median_cut(histogram)
}

/// Split the colour histogram until there are [`MAX_COLORS`] boxes.
fn median_cut(histogram: &HashMap<u32, u32>) -> Vec<[u8; 3]> {
    let mut entries: Vec<(u32, u32)> = histogram.iter().map(|(key, n)| (*key, *n)).collect();
    entries.sort_unstable();
    let mut boxes = vec![entries];

    while boxes.len() < MAX_COLORS {
        // Split the box that spans the widest range on one channel: that is
        // where a single average colour would be furthest from the pixels.
        let widest = boxes
            .iter()
            .enumerate()
            .filter(|(_, pixels)| pixels.len() > 1)
            .max_by_key(|(_, pixels)| range(pixels))
            .map(|(i, _)| i);
        let Some(index) = widest else {
            break;
        };
        let mut pixels = boxes.swap_remove(index);
        let channel = widest_channel(&pixels);
        pixels.sort_unstable_by_key(|(key, _)| (component(*key, channel), *key));
        let split = weighted_median(&pixels);
        let rest = pixels.split_off(split);
        boxes.push(pixels);
        boxes.push(rest);
    }

    let mut palette: Vec<[u8; 3]> = boxes.iter().map(|pixels| average(pixels)).collect();
    palette.sort_unstable();
    palette
}

/// The largest spread of any one channel in a box of colours.
fn range(pixels: &[(u32, u32)]) -> u32 {
    (0..3)
        .map(|channel| {
            let low = pixels
                .iter()
                .map(|(key, _)| component(*key, channel))
                .min()
                .unwrap_or(0);
            let high = pixels
                .iter()
                .map(|(key, _)| component(*key, channel))
                .max()
                .unwrap_or(0);
            high - low
        })
        .max()
        .unwrap_or(0)
}

/// The channel a box is widest on.
fn widest_channel(pixels: &[(u32, u32)]) -> usize {
    (0..3)
        .max_by_key(|channel| {
            let low = pixels
                .iter()
                .map(|(key, _)| component(*key, *channel))
                .min()
                .unwrap_or(0);
            let high = pixels
                .iter()
                .map(|(key, _)| component(*key, *channel))
                .max()
                .unwrap_or(0);
            high - low
        })
        .unwrap_or(0)
}

/// The index at which a channel-sorted box holds half its pixels.
fn weighted_median(pixels: &[(u32, u32)]) -> usize {
    let total: u64 = pixels.iter().map(|(_, n)| u64::from(*n)).sum();
    let mut seen = 0;
    for (i, (_, n)) in pixels.iter().enumerate() {
        seen += u64::from(*n);
        if seen * 2 >= total {
            return (i + 1).min(pixels.len() - 1);
        }
    }
    pixels.len() - 1
}

/// The pixel-weighted mean colour of a box.
fn average(pixels: &[(u32, u32)]) -> [u8; 3] {
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    for (key, n) in pixels {
        let [r, g, b] = unpack(*key);
        let weight = u64::from(*n);
        sum[0] += u64::from(r) * weight;
        sum[1] += u64::from(g) * weight;
        sum[2] += u64::from(b) * weight;
        count += weight;
    }
    if count == 0 {
        return [0, 0, 0];
    }
    [
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
    ]
}

/// A colour as one `u32`, so it can key a map.
fn packed(pixel: &[u8; 4]) -> u32 {
    u32::from(pixel[0]) << 16 | u32::from(pixel[1]) << 8 | u32::from(pixel[2])
}

const fn unpack(key: u32) -> [u8; 3] {
    [(key >> 16) as u8, (key >> 8) as u8, key as u8]
}

const fn component(key: u32, channel: usize) -> u32 {
    (key >> (16 - 8 * channel)) & 0xFF
}

/// A 0..=255 channel as the 0..=100 percentage the format wants.
fn percent(value: u8) -> u32 {
    (u32::from(value) * 100 + 127) / 255
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A buffer of `width * height` pixels of one colour.
    fn solid(width: usize, height: usize, rgba: [u8; 4]) -> Vec<u8> {
        rgba.repeat(width * height)
    }

    /// Read a sixel string back into the pixels it paints, as `(x, y) -> rgb`.
    ///
    /// Enough of the format to check what the encoder produced: declarations,
    /// colour selections, runs, `$` (same band) and `-` (next band). Nothing is
    /// recorded for a pixel that no colour paints.
    fn decode(sixel: &str) -> HashMap<(usize, usize), [u8; 3]> {
        let body = sixel.split_once('q').expect("a DCS introducer").1;
        // The raster attributes are the only part between `q` and the first `#`.
        let body = &body[body.find('#').expect("a colour")..];

        let mut declared: HashMap<u32, [u8; 3]> = HashMap::new();
        let mut painted = HashMap::new();
        let (mut color, mut x, mut band) = (0u32, 0usize, 0usize);
        let mut chars = body.chars().peekable();

        // A number runs until the first character that is not a digit.
        fn number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> u32 {
            let mut value = 0;
            while let Some(digit) = chars.peek().copied().and_then(|c| c.to_digit(10)) {
                chars.next();
                value = value * 10 + digit;
            }
            value
        }

        while let Some(c) = chars.next() {
            match c {
                '#' => {
                    color = number(&mut chars);
                    // A declaration continues `;2;r;g;b`, in percentages.
                    let mut parts = Vec::new();
                    while chars.peek().is_some_and(|d| *d == ';') {
                        chars.next();
                        parts.push(number(&mut chars));
                    }
                    if let [2, r, g, b] = parts[..] {
                        let channel = |value: u32| (value * 255 / 100) as u8;
                        declared.insert(color, [channel(r), channel(g), channel(b)]);
                    }
                }
                '!' => {
                    let run = number(&mut chars) as usize;
                    let mask = chars.next().expect("a run character") as u8 - 63;
                    for _ in 0..run {
                        record(&mut painted, mask, x, band, color, &declared);
                        x += 1;
                    }
                }
                '$' => x = 0,
                '-' => {
                    band += 1;
                    x = 0;
                }
                '\u{1b}' => break,
                byte => {
                    record(&mut painted, byte as u8 - 63, x, band, color, &declared);
                    x += 1;
                }
            }
        }
        painted
    }

    fn record(
        painted: &mut HashMap<(usize, usize), [u8; 3]>,
        mask: u8,
        x: usize,
        band: usize,
        color: u32,
        declared: &HashMap<u32, [u8; 3]>,
    ) {
        for bit in 0..6 {
            if mask & (1 << bit) != 0 {
                painted.insert((x, band * 6 + bit), declared[&color]);
            }
        }
    }

    #[test]
    fn one_pixel_paints_one_bit_and_declares_one_colour() {
        let out = encode(&solid(1, 1, [255, 0, 0, 255]), 1, 1);
        assert_eq!(out, "\x1bP0;1;0q\"1;1;1;1#0;2;100;0;0#0@\x1b\\");
    }

    #[test]
    fn a_flat_row_collapses_to_one_counted_run() {
        let out = encode(&solid(40, 1, [0, 0, 0, 255]), 40, 1);
        assert!(out.contains("#0!40@"), "got {out:?}");
    }

    #[test]
    fn each_band_paints_on_its_own_line() {
        // Twelve rows is two bands, each six rows of one colour, so each band is
        // a full column mask (`~` is 63) and the bands are separated by `-`.
        let out = encode(&solid(1, 12, [0, 0, 0, 255]), 1, 12);
        assert_eq!(out.matches('-').count(), 1, "got {out:?}");
        assert_eq!(out.matches('#').count(), 3, "one declaration, two paints");
        assert!(out.contains("#0~-#0~"), "got {out:?}");
    }

    #[test]
    fn a_pixel_lands_in_its_own_row_and_column() {
        // Two pixels in opposite corners of a tall image: one in the first row
        // of the first band, one in the last row of the second.
        let (w, h) = (3, 7);
        let mut rgba = vec![0u8; w * h * 4];
        rgba[0..4].copy_from_slice(&[255, 0, 0, 255]);
        let last = ((h - 1) * w) * 4;
        rgba[last..last + 4].copy_from_slice(&[0, 0, 255, 255]);

        let painted = decode(&encode(&rgba, w, h));
        assert_eq!(painted.len(), 2, "exactly two pixels are painted");
        assert_eq!(painted[&(0, 0)], [255, 0, 0]);
        assert_eq!(painted[&(0, 6)], [0, 0, 255]);
    }

    #[test]
    fn a_transparent_pixel_is_left_to_the_terminal() {
        let mut rgba = solid(1, 1, [0, 0, 0, 255]);
        rgba.extend_from_slice(&[0, 0, 0, 0]);
        let out = encode(&rgba, 2, 1);
        assert!(out.ends_with("#0@\x1b\\"), "got {out:?}");
        assert!(!out.contains('?'), "a blank column is not painted");
    }

    #[test]
    fn many_colours_are_cut_down_to_the_palette_size() {
        // 1024 distinct colours: four times what a palette can hold.
        let mut histogram: HashMap<u32, u32> = HashMap::new();
        for r in 0..16u32 {
            for g in 0..16u32 {
                for b in 0..4u32 {
                    histogram.insert(r << 20 | g << 12 | b << 4, 1);
                }
            }
        }
        assert_eq!(histogram.len(), 1024);
        assert_eq!(palette(&histogram).len(), MAX_COLORS);
    }

    /// A chart-like image: a white field, three bars, a blended halo around
    /// them (which is what antialiasing produces) and a gradient strip.
    fn chart_like(width: usize, height: usize) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let bar = (x / (width / 3).max(1)) % 3;
                let in_bar = y > height / 4 && y < height * 3 / 4;
                let rgb = if x % (width / 8).max(1) == 0 {
                    let t = (x * 255 / width.max(1)) as u8;
                    [t, 40, 255 - t]
                } else if in_bar {
                    // A halo: the bar colour blended towards the white field.
                    let alpha = (x % 7) as u32 * 255 / 7 + 1;
                    let bar = [[70u32, 130, 180], [240, 160, 60], [90, 170, 110]][bar];
                    let blend = |c: u32| ((c * alpha + 255 * (255 - alpha)) / 255) as u8;
                    [blend(bar[0]), blend(bar[1]), blend(bar[2])]
                } else {
                    [255, 255, 255]
                };
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        rgba
    }

    #[test]
    fn the_palette_stays_close_to_the_source_colours() {
        let (w, h) = (160, 120);
        let rgba = chart_like(w, h);
        let painted = decode(&encode(&rgba, w, h));
        assert_eq!(
            painted.len(),
            w * h,
            "every pixel of an opaque image is painted"
        );

        let mut error = 0u64;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let got = painted[&(x, y)];
                for channel in 0..3 {
                    error += (i32::from(rgba[i + channel]) - i32::from(got[channel])).unsigned_abs()
                        as u64;
                }
            }
        }
        // Sixel states a colour in whole percentages, so about one level per
        // channel is unavoidable; anything above a few means the palette or the
        // channel order is wrong.
        let mean = error as f64 / (w * h * 3) as f64;
        assert!(mean < 4.0, "mean channel error {mean:.2}");
    }

    #[test]
    fn the_same_image_encodes_to_the_same_bytes_twice() {
        // 4096 distinct colours, so the palette comes from the median cut, whose
        // result must not depend on hash-map order.
        let (w, h) = (64, 64);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8, 255]);
            }
        }

        let out = encode(&rgba, w, h);
        assert!(out.starts_with("\x1bP0;1;0q\"1;1;64;64"), "got {out:?}");
        assert_eq!(out, encode(&rgba, w, h));
    }
}
