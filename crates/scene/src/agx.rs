//! Built-in AgX view transform.
//!
//! Matrices and curve fit come from three.js' `AgXToneMapping` (MIT, Copyright 2010-2024 three.js
//! authors), which follows Blender's AgX using Benjamin Wrensch's polynomial (MIT). See NOTICE.md.
use glam::{Mat3, Vec3};

const TO_REC2020: Mat3 = Mat3::from_cols(
    Vec3::new(0.6274, 0.0691, 0.0164),
    Vec3::new(0.3293, 0.9195, 0.0880),
    Vec3::new(0.0433, 0.0113, 0.8956),
);
const FROM_REC2020: Mat3 = Mat3::from_cols(
    Vec3::new(1.6605, -0.1246, -0.0182),
    Vec3::new(-0.5876, 1.1329, -0.1006),
    Vec3::new(-0.0728, -0.0083, 1.1187),
);
const INSET: Mat3 = Mat3::from_cols(
    Vec3::new(0.856627153315983, 0.137318972929847, 0.11189821299995),
    Vec3::new(0.0951212405381588, 0.761241990602591, 0.0767994186031903),
    Vec3::new(0.0482516061458583, 0.101439036467562, 0.811302368396859),
);
const OUTSET: Mat3 = Mat3::from_cols(
    Vec3::new(1.1271005818144368, -0.1413297634984383, -0.14132976349843826),
    Vec3::new(-0.11060664309660323, 1.157823702216272, -0.11060664309660294),
    Vec3::new(-0.016493938717834573, -0.016493938717834257, 1.2519364065950405),
);
const MIN_EV: f32 = -12.47393;
const MAX_EV: f32 = 4.026069;

fn srgb_encode(v: f32) -> f32 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Linear Rec.709 to display-encoded sRGB in 0..1.
pub fn agx(rgb: [f32; 3]) -> [f32; 3] {
    let rgb = rgb.map(|v| if v.is_finite() { v } else { 0.0 });
    let c = (INSET * (TO_REC2020 * Vec3::from(rgb))).max(Vec3::splat(1e-10));
    let x = c.to_array().map(|v| {
        let x = ((v.log2() - MIN_EV) / (MAX_EV - MIN_EV)).clamp(0.0, 1.0);
        let (x2, x4) = (x * x, x * x * x * x);
        15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
            - 0.00232
    });
    let c = OUTSET * Vec3::from(x);
    let c = FROM_REC2020 * Vec3::from(c.to_array().map(|v| v.max(0.0).powf(2.2)));
    c.to_array().map(|v| srgb_encode(v.clamp(0.0, 1.0)))
}

/// Plain sRGB without tone mapping.
pub fn standard(rgb: [f32; 3]) -> [f32; 3] {
    rgb.map(|v| srgb_encode(if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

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
