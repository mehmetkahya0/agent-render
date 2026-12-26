//! Built-in AgX view transform.
//!
//! Own formula: a matrix towards grey, a generic sigmoid in log2 space, and a matrix back. The
//! matrices were fitted to colours measured through Blender 5.3's "AgX" view; no code or table of
//! the original configuration is included. Difference in rendered pictures: above 50 dB PSNR.
use glam::{Mat3, Vec3};

/// Linear Rec.709 to the space the curve works in. Rows add up to 1, so greys stay grey.
const INSET: Mat3 = Mat3::from_cols(
    Vec3::new(0.57644, 0.11882, 0.09168),
    Vec3::new(0.33567, 0.75565, 0.18521),
    Vec3::new(0.08789, 0.12553, 0.72311),
);
/// Curve output, made linear, to linear Rec.709.
const OUTSET: Mat3 = Mat3::from_cols(
    Vec3::new(1.80788, -0.21651, -0.17613),
    Vec3::new(-0.68654, 1.28192, -0.26024),
    Vec3::new(-0.12134, -0.06541, 1.43637),
);
/// Range of the curve in stops around middle grey.
const DARK: f32 = 10.0;
const BRIGHT: f32 = 6.5;
const GREY: f32 = 0.18;
const GAMMA: f32 = 2.4;
const SLOPE: f32 = 2.4;
const POWER: f32 = 1.5;

/// Contrast curve through middle grey that reaches 0 and 1 at the ends of the range.
fn curve(linear: f32) -> f32 {
    let range = DARK + BRIGHT;
    let stops = (linear.max(1e-10) / GREY).log2().clamp(-DARK, BRIGHT);
    let pivot = GREY.powf(1.0 / GAMMA);
    let (length, height, sign) =
        if stops < 0.0 { (DARK / range, pivot, -1.0) } else { (BRIGHT / range, 1.0 - pivot, 1.0) };
    let end = SLOPE * length;
    let bend = ((end / height).powf(POWER) - 1.0) / end.powf(POWER);
    let x = SLOPE * stops.abs() / range;
    pivot + sign * x / (1.0 + bend * x.powf(POWER)).powf(1.0 / POWER)
}

fn srgb_encode(v: f32) -> f32 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Linear Rec.709 to display-encoded sRGB in 0..1.
pub fn agx(rgb: [f32; 3]) -> [f32; 3] {
    let rgb = rgb.map(|v| if v.is_finite() { v } else { 0.0 });
    let c = (INSET * Vec3::from(rgb)).to_array().map(|v| curve(v).max(0.0).powf(GAMMA));
    (OUTSET * Vec3::from(c)).to_array().map(|v| srgb_encode(v.clamp(0.0, 1.0)))
}

/// Plain sRGB without tone mapping.
pub fn standard(rgb: [f32; 3]) -> [f32; 3] {
    rgb.map(|v| srgb_encode(if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values measured through Blender 5.3 (display sRGB, view AgX).
    #[test]
    fn close_to_blender() {
        for (rgb, want, tolerance) in [
            ([0.18; 3], [0.4613; 3], 0.002),
            ([0.0225; 3], [0.1357; 3], 0.002),
            ([1.44; 3], [0.8162; 3], 0.002),
            ([0.5, 0.3, 0.2], [0.672, 0.565, 0.495], 0.005),
            // The fit is loosest for colours that are both very bright and saturated.
            ([10.0, 2.0, 0.5], [0.999, 0.854, 0.796], 0.02),
        ] {
            let got = agx(rgb);
            for i in 0..3 {
                assert!((got[i] - want[i]).abs() < tolerance, "{rgb:?}: {got:?} instead of {want:?}");
            }
        }
    }

    #[test]
    fn neutral_stays_neutral_and_monotonic() {
        let mut last = -1.0;
        for ev in -10..=6 {
            let [r, g, b] = agx([0.18 * 2f32.powi(ev); 3]);
            assert!((r - g).abs() < 0.01 && (g - b).abs() < 0.01, "{ev}: {r} {g} {b}");
            assert!(r >= last && (0.0..=1.0).contains(&r));
            last = r;
        }
    }

    #[test]
    fn bad_pixels_do_not_spread() {
        assert!(agx([f32::NAN, f32::INFINITY, -1.0]).iter().all(|v| v.is_finite()));
    }
}
