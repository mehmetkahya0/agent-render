//! 8-bit pictures: PNG, measurements and comparison.
use scene::{Error, Result, Warning};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, PartialEq, Debug)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub alpha: Option<Vec<u8>>,
}

pub fn save(
    path: &Path,
    write: impl FnOnce(&mut Vec<u8>) -> std::result::Result<(), String>,
) -> Result<()> {
    let mut data = Vec::new();
    write(&mut data).map_err(|e| Error::new("write_failed", format!("{}: {e}", path.display())))?;
    scene::export::write_atomic(path, &data)
}

/// Scene-linear RGB for measurements.
pub fn write_pfm(path: &Path, rgba: &[f32], width: usize) -> Result<()> {
    let height = rgba.len() / 4 / width;
    save(path, |data| {
        data.extend(format!("PF\n{width} {height}\n-1.0\n").bytes());
        for row in rgba.chunks_exact(width * 4).rev() {
            for p in row.as_chunks::<4>().0 {
                p[..3].iter().for_each(|v| data.extend(v.to_le_bytes()));
            }
        }
        Ok(())
    })
}

impl Image {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgb: vec![0; width * height * 3],
            alpha: None,
        }
    }

    pub fn from_display(rgba: &[f32], width: usize) -> Self {
        let rgb = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect();
        Self {
            width,
            height: rgba.len() / 4 / width,
            rgb,
            alpha: None,
        }
    }

    pub fn paste(&mut self, other: &Image, x: usize, y: usize) {
        for row in 0..other.height {
            let to = ((y + row) * self.width + x) * 3;
            let from = row * other.width * 3;
            self.rgb[to..to + other.width * 3]
                .copy_from_slice(&other.rgb[from..from + other.width * 3]);
        }
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        save(path, |data| {
            let mut e = png::Encoder::new(data, self.width as u32, self.height as u32);
            e.set_color(if self.alpha.is_some() {
                png::ColorType::Rgba
            } else {
                png::ColorType::Rgb
            });
            e.set_depth(png::BitDepth::Eight);
            e.set_compression(png::Compression::Fast);
            e.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut w = e.write_header().map_err(|e| e.to_string())?;
            if let Some(alpha) = &self.alpha {
                let pixels: Vec<_> = self
                    .rgb
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(alpha)
                    .flat_map(|(p, &a)| [p[0], p[1], p[2], a])
                    .collect();
                w.write_image_data(&pixels).map_err(|e| e.to_string())
            } else {
                w.write_image_data(&self.rgb).map_err(|e| e.to_string())
            }
        })
    }

    pub fn read(path: &Path) -> Result<Self> {
        let bad = |e: String| Error::new("bad_image", format!("{}: {e}", path.display()));
        let file = std::fs::File::open(path)
            .map_err(|e| Error::new("file_not_found", format!("{}: {e}", path.display())))?;
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|e| bad(e.to_string()))?;
        if reader.info().width as u64 * reader.info().height as u64 > 8192 * 8192 {
            return Err(bad("image exceeds 64 megapixels".into()));
        }
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| bad("too large".into()))?;
        let mut data = vec![0; size];
        let info = reader
            .next_frame(&mut data)
            .map_err(|e| bad(e.to_string()))?;
        let channels = info.color_type.samples();
        let rgb = data[..info.buffer_size()]
            .chunks_exact(channels)
            .flat_map(|p| {
                if channels < 3 {
                    [p[0]; 3]
                } else {
                    [p[0], p[1], p[2]]
                }
            })
            .collect();
        let alpha = matches!(channels, 2 | 4).then(|| {
            data[..info.buffer_size()]
                .chunks_exact(channels)
                .map(|p| p[channels - 1])
                .collect()
        });
        Ok(Self {
            width: info.width as usize,
            height: info.height as usize,
            rgb,
            alpha,
        })
    }

    /// Problems visible in the picture itself.
    pub fn problems(&self) -> Option<Warning> {
        let n = self.alpha.as_ref().map_or(self.rgb.len() / 3, |a| {
            a.iter().filter(|&&v| v != 0).count()
        });
        if n == 0 {
            return Some(Warning::new(
                "empty_image",
                "the entire image is transparent",
            ));
        }
        let share = |test: &dyn Fn(&[u8]) -> bool| {
            self.rgb
                .as_chunks::<3>()
                .0
                .iter()
                .enumerate()
                .filter(|(i, p)| self.alpha.as_ref().is_none_or(|a| a[*i] != 0) && test(*p))
                .count() as f32
                / n as f32
        };
        let black = share(&|p| p.iter().all(|v| *v < 8));
        let white = share(&|p| p.iter().all(|v| *v > 245));
        if black > 0.9 {
            let message = format!(
                "{:.0}% of the picture is black; add light or raise exposure",
                black * 100.0
            );
            Some(Warning::new("black_image", message))
        } else if white > 0.25 {
            let message = format!(
                "{:.0}% of the picture is burnt out; lower light or exposure",
                white * 100.0
            );
            Some(Warning::new("overexposed", message))
        } else {
            None
        }
    }
}

const BLOCK: usize = 8;

/// Marks changed areas of `b` in red. Averaging over blocks keeps render noise out.
pub fn diff(a: &Image, b: &Image, threshold: f32) -> Result<(Image, Value)> {
    if (a.width, a.height) != (b.width, b.height) {
        return Err(Error::new(
            "size_mismatch",
            format!(
                "{}x{} and {}x{} cannot be compared",
                a.width, a.height, b.width, b.height
            ),
        ));
    }
    let (w, h) = (b.width, b.height);
    let (bw, bh) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
    let change: Vec<u8> = a
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(b.rgb.as_chunks::<3>().0)
        .enumerate()
        .map(|(i, (p, q))| {
            let opacity = |im: &Image| im.alpha.as_ref().map_or(255, |v| v[i]);
            let (x, y) = (opacity(a), opacity(b));
            let premul = |v: u8, alpha: u8| ((v as u16 * alpha as u16 + 127) / 255) as u8;
            (0..3)
                .map(|c| premul(p[c], x).abs_diff(premul(q[c], y)))
                .max()
                .unwrap()
                .max(x.abs_diff(y))
        })
        .collect();
    let pixels = |block: usize| {
        let (x0, y0) = (block % bw * BLOCK, block / bw * BLOCK);
        (y0..(y0 + BLOCK).min(h))
            .flat_map(move |y| (x0..(x0 + BLOCK).min(w)).map(move |x| y * w + x))
    };
    let changed: Vec<bool> = (0..bw * bh)
        .map(|block| {
            let (sum, n) =
                pixels(block).fold((0u32, 0u32), |(s, n), i| (s + change[i] as u32, n + 1));
            sum as f32 / n as f32 / 255.0 > threshold
        })
        .collect();

    // Connected groups of blocks, largest first.
    let mut seen = vec![false; changed.len()];
    let mut regions: Vec<(usize, [usize; 4])> = Vec::new();
    for start in 0..changed.len() {
        if !changed[start] || std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let (mut stack, mut count) = (vec![start], 0);
        let mut r = [usize::MAX, usize::MAX, 0, 0];
        while let Some(i) = stack.pop() {
            let (x, y) = (i % bw, i / bw);
            count += 1;
            r = [r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)];
            for ny in y.saturating_sub(1)..(y + 2).min(bh) {
                for nx in x.saturating_sub(1)..(x + 2).min(bw) {
                    let j = ny * bw + nx;
                    if changed[j] && !std::mem::replace(&mut seen[j], true) {
                        stack.push(j);
                    }
                }
            }
        }
        let [x0, y0, x1, y1] = [
            r[0] * BLOCK,
            r[1] * BLOCK,
            (r[2] * BLOCK).min(w),
            (r[3] * BLOCK).min(h),
        ];
        regions.push((count, [x0, y0, x1 - x0, y1 - y0]));
    }
    regions.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let region = regions.iter().map(|(_, r)| *r).reduce(|a, b| {
        let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
        [
            x,
            y,
            (a[0] + a[2]).max(b[0] + b[2]) - x,
            (a[1] + a[3]).max(b[1] + b[3]) - y,
        ]
    });

    let mut out = Image::new(w, h);
    for (block, &is_changed) in changed.iter().enumerate() {
        for i in pixels(block) {
            let p = &b.rgb[i * 3..i * 3 + 3];
            let grey = ((p[0] as u32 * 2 + p[1] as u32 * 5 + p[2] as u32) / 8 * 2 / 5) as u8;
            let red = if is_changed {
                (change[i] as u32 * 3).min(255) as u8
            } else {
                0
            };
            out.rgb[i * 3..i * 3 + 3].copy_from_slice(&[grey.max(red), grey, grey]);
        }
    }
    for (_, [x, y, rw, rh]) in regions.iter().take(5) {
        for px in *x..x + rw {
            for py in *y..y + rh {
                if px < x + 2 || py < y + 2 || px + 2 >= x + rw || py + 2 >= y + rh {
                    let i = (py * w + px) * 3;
                    out.rgb[i..i + 3].copy_from_slice(&[255, 210, 0]);
                }
            }
        }
    }
    let round = |v: f64| (v * 1e4).round() / 1e4;
    let blocks = changed.iter().filter(|c| **c).count();
    let mean = change.iter().map(|c| *c as f64).sum::<f64>() / change.len().max(1) as f64 / 255.0;
    let mse = a
        .rgb
        .iter()
        .zip(&b.rgb)
        .map(|(&x, &y)| f64::from(x.abs_diff(y)).powi(2))
        .sum::<f64>()
        / a.rgb.len().max(1) as f64;
    let info = json!({
        "identical": mse == 0.0 && change.iter().all(|&d| d == 0),
        "psnr_rgb_db": (mse > 0.0).then(|| round(10.0 * (255.0 * 255.0 / mse).log10())),
        "changed": blocks > 0,
        "changed_share": round(blocks as f64 / changed.len().max(1) as f64),
        "mean_difference": round(mean),
        "region": region,
        "regions": regions.iter().take(5).map(|(_, r)| r).collect::<Vec<_>>(),
        "region_format": "[x, y, width, height] in pixels from the top left",
    });
    Ok((out, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_and_psnr_are_measured_separately() {
        let mut a = Image::new(8, 8);
        let mut b = a.clone();
        b.alpha = Some(vec![0; 64]);
        let info = diff(&a, &b, 0.03).unwrap().1;
        assert_eq!(info["changed"], true);
        assert_eq!(info["identical"], false);
        assert!(info["psnr_rgb_db"].is_null());
        a.rgb.fill(255);
        assert_eq!(diff(&a, &b, 0.03).unwrap().1["psnr_rgb_db"], 0.0);
    }

    #[test]
    fn diff_finds_separate_regions_and_ignores_noise() {
        let mut a = Image::new(100, 60);
        a.rgb.fill(100);
        let mut b = a.clone();
        for (i, v) in b.rgb.iter_mut().enumerate() {
            *v += (i * 7 % 5) as u8;
        }
        assert_eq!(diff(&a, &b, 0.03).unwrap().1["changed"], false);
        for (x0, y0) in [(16, 8), (80, 40)] {
            for y in y0..y0 + 10 {
                for x in x0..x0 + 16 {
                    b.rgb[(y * 100 + x) * 3] = 250;
                }
            }
        }
        let info = diff(&a, &b, 0.03).unwrap().1;
        assert_eq!(info["regions"].as_array().unwrap().len(), 2);
        assert_eq!(info["region"], json!([16, 8, 80, 48]));
        assert_eq!(
            diff(&a, &Image::new(5, 5), 0.03).unwrap_err().code,
            "size_mismatch"
        );
    }

    #[test]
    fn black_and_burnt_out_pictures_are_reported() {
        let mut i = Image::new(10, 10);
        assert_eq!(i.problems().unwrap().code, "black_image");
        i.rgb.fill(120);
        assert!(i.problems().is_none());
        i.rgb.fill(255);
        assert_eq!(i.problems().unwrap().code, "overexposed");
    }

    #[test]
    fn png_round_trip() {
        let mut i = Image::new(7, 3);
        i.rgb.iter_mut().enumerate().for_each(|(n, v)| *v = n as u8);
        let path = std::env::temp_dir().join(format!("agent-render-{}.png", std::process::id()));
        i.write(&path).unwrap();
        assert_eq!(Image::read(&path).unwrap(), i);
        std::fs::remove_file(path).unwrap();
    }
}
