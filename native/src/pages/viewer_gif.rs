//! Looping GIFs of rendered frames, with one palette for the whole animation as bedrock-skin makes them.
use image::{Delay, Frame, RgbaImage, codecs::gif::{GifEncoder, Repeat}};
use std::collections::{HashMap, hash_map::Entry};

type Color = [u8; 3];

/// Frames arrive uncompressed and there can be hundreds, so each is kept as runs of one colour (None is see-through).
type Runs = Vec<(Option<Color>, u32)>;

pub fn encode(frames: impl Iterator<Item = RgbaImage>, fps: f64) -> Option<Vec<u8>> {
    let (mut size, mut kept, mut count) = ((0, 0), vec![], HashMap::<Color, u64>::new());
    for f in frames {
        size = f.dimensions();
        let mut runs: Runs = vec![];
        for p in f.pixels() {
            let c = (p[3] >= 128).then_some([p[0], p[1], p[2]]);
            match runs.last_mut() {
                Some(r) if r.0 == c => r.1 += 1,
                _ => runs.push((c, 1)),
            }
        }
        for (c, n) in &runs {
            if let Some(c) = c {
                *count.entry(*c).or_default() += *n as u64;
            }
        }
        kept.push(runs);
    }
    if kept.is_empty() {
        return None;
    }
    let mut colors: Vec<_> = count.into_iter().collect();
    colors.sort_by_key(|(c, n)| (std::cmp::Reverse(*n), *c));
    let palette: Vec<Color> = colors.iter().take(255).map(|c| c.0).collect();
    let mut shown: HashMap<Color, Color> = palette.iter().map(|c| (*c, *c)).collect();

    let delay = (100.0 / fps).round().max(2.0) as u32 * 10;
    let mut out = vec![];
    let mut gif = GifEncoder::new(&mut out);
    gif.set_repeat(Repeat::Infinite).ok()?;
    for runs in kept {
        let mut pixels = Vec::with_capacity((size.0 * size.1 * 4) as usize);
        for (c, n) in runs {
            let p = c.map_or([0; 4], |c| {
                let [r, g, b] = match shown.entry(c) {
                    Entry::Occupied(e) => *e.get(),
                    Entry::Vacant(e) => *e.insert(*palette.iter().min_by_key(|p| (0..3).map(|i| (p[i] as i32 - c[i] as i32).pow(2)).sum::<i32>()).unwrap()),
                };
                [r, g, b, 255]
            });
            pixels.extend(std::iter::repeat_n(p, n as usize).flatten());
        }
        let img = RgbaImage::from_raw(size.0, size.1, pixels)?;
        gif.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay, 1))).ok()?;
    }
    drop(gif);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{AnimationDecoder, Rgba, codecs::gif::GifDecoder};

    #[test]
    fn frames_survive_and_extra_colours_become_their_nearest() {
        let frame = |shift: u32| RgbaImage::from_fn(32, 32, |x, y| match (x + y * 32 + shift) % 1024 {
            i if i < 100 => Rgba([0, 0, 0, 0]),
            i if i < 700 => Rgba([200, 10, 10, 255]),
            i => Rgba([(i / 4) as u8, 100, (i % 256) as u8, 255]),
        });
        let data = encode([frame(0), frame(50)].into_iter(), 60.0).unwrap();
        let back = GifDecoder::new(std::io::Cursor::new(data)).unwrap().into_frames().collect_frames().unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].delay().numer_denom_ms(), (20, 1));
        for (f, want) in back.iter().zip([frame(0), frame(50)]) {
            for (a, b) in f.buffer().pixels().zip(want.pixels()) {
                assert_eq!(a[3], b[3]);
                assert!(b[3] == 0 || b[0] != 200 || a == b, "the most used colour is exact");
            }
        }
        assert!(encode(std::iter::empty(), 20.0).is_none());
    }
}
