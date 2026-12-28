//! Basic shapes, Y up and centred on the origin.
use crate::{Error, Primitive, Result};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

// Duplicate UV vertices on the seam must coincide exactly in geometric space.
fn circle(u: f32) -> (f32, f32) {
    match u {
        0.0 | 1.0 => (0.0, 1.0),
        0.25 => (1.0, 0.0),
        0.5 => (0.0, -1.0),
        0.75 => (-1.0, 0.0),
        _ => (u * TAU).sin_cos(),
    }
}

#[derive(Default)]
struct Builder {
    p: Primitive,
    normals: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
}

impl Builder {
    fn vertex(&mut self, p: Vec3, n: Vec3, uv: [f32; 2]) -> u32 {
        self.p.positions.push(p.into());
        self.normals.push(n.normalize_or_zero().into());
        self.uv.push(uv);
        self.p.positions.len() as u32 - 1
    }

    /// Grid of (u, v) samples. Triangles face the side the normals point to.
    fn grid(&mut self, nu: u32, nv: u32, f: impl Fn(f32, f32) -> (Vec3, Vec3)) {
        let start = self.p.positions.len() as u32;
        for j in 0..=nv {
            for i in 0..=nu {
                let (u, v) = (i as f32 / nu as f32, j as f32 / nv as f32);
                let (p, n) = f(u, v);
                self.vertex(p, n, [u, v]);
            }
        }
        for j in 0..nv {
            for i in 0..nu {
                let a = start + j * (nu + 1) + i;
                let (b, c, d) = (a + 1, a + nu + 2, a + nu + 1);
                self.triangle(a, b, c);
                self.triangle(a, c, d);
            }
        }
    }

    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        let at = |i: u32| Vec3::from(self.p.positions[i as usize]);
        let face = (at(b) - at(a)).cross(at(c) - at(a));
        if face.length_squared() == 0.0 {
            return;
        }
        let n: Vec3 = [a, b, c].iter().map(|i| Vec3::from(self.normals[*i as usize])).sum();
        self.p.indices.extend(if face.dot(n) >= 0.0 { [a, b, c] } else { [a, c, b] });
    }

    fn disc(&mut self, y: f32, radius: f32, up: f32, segments: u32) {
        let n = Vec3::Y * up;
        let centre = self.vertex(Vec3::Y * y, n, [0.5, 0.5]);
        let ring: Vec<u32> = (0..=segments)
            .map(|i| {
                let (s, c) = circle(i as f32 / segments as f32);
                self.vertex(Vec3::new(s * radius, y, c * radius), n, [0.5 + s / 2.0, 0.5 + c / 2.0])
            })
            .collect();
        for w in ring.windows(2) {
            self.triangle(centre, w[0], w[1]);
        }
    }

    fn finish(mut self) -> Primitive {
        self.p.normals = Some(self.normals);
        self.p.uv[0] = Some(self.uv);
        self.p
    }
}

pub fn cube(size: [f32; 3]) -> Primitive {
    let half = Vec3::from(size) / 2.0;
    let mut b = Builder::default();
    for n in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
        let up = if n.y != 0.0 { Vec3::NEG_Z * n.y } else { Vec3::Y };
        let right = up.cross(n);
        b.grid(1, 1, |u, v| ((n + right * (2.0 * u - 1.0) + up * (2.0 * v - 1.0)) * half, n));
    }
    b.finish()
}

fn check_bevel(radius: f32, limit: f32, segments: u32) -> Result<()> {
    if !(0.0..limit).contains(&radius) || !(1..=32).contains(&segments) {
        return Err(Error::new(
            "bad_value",
            format!("bevel must be non-negative and smaller than {limit}; bevel_segments must be 1..32"),
        ));
    }
    Ok(())
}

/// Six flat faces, twelve quarter cylinders and eight spherical octants.
/// The edge and corner samples use the same normalized integer vectors to
/// close their seams, including at a single segment (straight chamfer).
pub fn beveled_cube(size: [f32; 3], radius: f32, segments: u32) -> Result<Primitive> {
    let half = Vec3::from(size) * 0.5;
    check_bevel(radius, half.min_element(), segments)?;
    if radius == 0.0 {
        return Ok(cube(size));
    }
    let inner = half - radius;
    let mut b = Builder::default();
    for n in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
        let up = if n.y != 0.0 { Vec3::NEG_Z * n.y } else { Vec3::Y };
        let right = up.cross(n);
        b.grid(1, 1, |u, v| {
            let point = (n + right * (2.0 * u - 1.0) + up * (2.0 * v - 1.0)) * inner;
            (point + n * radius, n)
        });
    }
    let count = segments as f32;
    for (a, b_axis, along) in [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::Z, Vec3::X, Vec3::Y),
    ] {
        for p in [a, -a] {
            for q in [b_axis, -b_axis] {
                b.grid(segments, 1, |u, v| {
                    let i = (u * count).round();
                    let n = (p * (count - i) + q * i).normalize();
                    let centre = (p + q + along * (2.0 * v - 1.0)) * inner;
                    (centre + n * radius, n)
                });
            }
        }
    }
    for octant in 0..8 {
        let sign = |mask| if octant & mask == 0 { -1.0 } else { 1.0 };
        let signs = Vec3::new(sign(1), sign(2), sign(4));
        let centre = signs * inner;
        let mut previous = 0;
        for row in 0..=segments {
            let first = b.p.positions.len() as u32;
            for col in 0..=row {
                let n = (signs * Vec3::new((segments - row) as f32, (row - col) as f32, col as f32)).normalize();
                let i = b.vertex(centre + n * radius, n, [row as f32 / count, col as f32 / count]);
                if col > 0 {
                    b.triangle(previous + col - 1, i - 1, i);
                    if col < row {
                        b.triangle(previous + col - 1, i, previous + col);
                    }
                }
            }
            previous = first;
        }
    }
    Ok(b.finish())
}

pub fn plane(size: [f32; 2]) -> Primitive {
    let mut b = Builder::default();
    b.grid(1, 1, |u, v| (Vec3::new((u - 0.5) * size[0], 0.0, (0.5 - v) * size[1]), Vec3::Y));
    b.finish()
}

pub fn sphere(radius: f32) -> Primitive {
    let mut b = Builder::default();
    b.grid(96, 48, |u, v| {
        let (st, ct) = circle(u);
        let (sp, cp) = match v {
            0.0 => (-1.0, 0.0),
            1.0 => (1.0, 0.0),
            _ => ((v - 0.5) * PI).sin_cos(),
        };
        let n = Vec3::new(cp * st, sp, cp * ct);
        (n * radius, n)
    });
    b.finish()
}

/// Cylinder, or a cone when `top` is zero.
pub fn cylinder(bottom: f32, top: f32, height: f32) -> Primitive {
    let mut b = Builder::default();
    let slope = (bottom - top) / height;
    b.grid(96, 1, |u, v| {
        let (s, c) = circle(u);
        let r = bottom + (top - bottom) * v;
        (Vec3::new(s * r, (v - 0.5) * height, c * r), Vec3::new(s, slope, c))
    });
    b.disc(-height / 2.0, bottom, -1.0, 96);
    if top > 0.0 {
        b.disc(height / 2.0, top, 1.0, 96);
    }
    b.finish()
}

/// Rounded rims tangent to both flat discs and the cylindrical wall.
pub fn beveled_cylinder(radius: f32, height: f32, bevel: f32, segments: u32) -> Result<Primitive> {
    check_bevel(bevel, radius.min(height * 0.5), segments)?;
    if bevel == 0.0 {
        return Ok(cylinder(radius, radius, height));
    }
    let mut b = Builder::default();
    let r = radius - bevel;
    let half = height * 0.5;
    let rows = 2 * segments + 1;
    b.grid(96, rows, |u, v| {
        let (s, c) = circle(u);
        let axis = Vec3::new(s, 0.0, c);
        let k = (v * rows as f32).round() as u32;
        let (sign, j) = if k <= segments { (-1.0, segments - k) } else { (1.0, k - segments - 1) };
        let (sin, cos) = circle(j as f32 / (4 * segments) as f32);
        let n = axis * cos + Vec3::Y * (sin * sign);
        let y = if j == segments { half } else { half - bevel + sin * bevel };
        (axis * (r + bevel * cos) + Vec3::Y * (y * sign), n)
    });
    b.disc(-half, r, -1.0, 96);
    b.disc(half, r, 1.0, 96);
    Ok(b.finish())
}

pub fn torus(radius: f32, tube: f32) -> Primitive {
    let mut b = Builder::default();
    b.grid(128, 48, |u, v| {
        let ((s, c), (sv, cv)) = (circle(u), circle(v));
        let n = Vec3::new(s * cv, sv, c * cv);
        (Vec3::new(s, 0.0, c) * radius + n * tube, n)
    });
    b.finish()
}

/// Polygons are split as fans, so faces are expected to be convex.
pub fn from_faces(vertices: &[[f32; 3]], faces: &[Vec<u32>], smooth: bool) -> Result<Primitive> {
    if vertices.len() < 3 || faces.is_empty() {
        return Err(Error::new("bad_mesh", "need at least 3 vertices and 1 face"));
    }
    if let Some(i) = vertices.iter().position(|v| v.iter().any(|c| !c.is_finite())) {
        return Err(Error::new("bad_mesh", format!("vertex {i} is not finite")));
    }
    let mut p = Primitive { positions: vertices.to_vec(), ..Default::default() };
    for (i, face) in faces.iter().enumerate() {
        if face.len() < 3 {
            return Err(Error::new("bad_mesh", format!("face {i} has fewer than 3 vertices")));
        }
        if let Some(bad) = face.iter().find(|v| **v as usize >= vertices.len()) {
            return Err(Error::new(
                "bad_mesh",
                format!("face {i} uses vertex {bad}, only {} exist", vertices.len()),
            ));
        }
        for k in 1..face.len() - 1 {
            p.indices.extend([face[0], face[k], face[k + 1]]);
        }
    }
    if smooth {
        let mut n = vec![Vec3::ZERO; vertices.len()];
        for t in p.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(vertices[i as usize]));
            let face = (b - a).cross(c - a);
            t.iter().for_each(|i| n[*i as usize] += face);
        }
        p.normals = Some(n.iter().map(|n| n.normalize_or(Vec3::Y).into()).collect());
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signed volume is positive only when all triangles wind outwards.
    fn volume(p: &Primitive) -> f32 {
        let v = |i: u32| Vec3::from(p.positions[i as usize]);
        p.indices.chunks(3).map(|t| v(t[0]).dot(v(t[1]).cross(v(t[2]))) / 6.0).sum()
    }

    #[test]
    fn shapes_are_closed_and_have_the_right_volume() {
        let cases = [
            (cube([1.0, 2.0, 3.0]), 6.0),
            (sphere(1.0), 4.0 / 3.0 * PI),
            (cylinder(1.0, 1.0, 2.0), 2.0 * PI),
            (cylinder(1.0, 0.0, 3.0), PI),
            (torus(2.0, 0.5), 2.0 * PI * PI * 2.0 * 0.25),
        ];
        for (i, (p, expected)) in cases.iter().enumerate() {
            let v = volume(p);
            assert!((v - expected).abs() / expected < 0.01, "shape {i}: {v} vs {expected}");
        }
    }

    #[test]
    fn face_list_is_validated() {
        let v = [[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        assert_eq!(from_faces(&v, &[vec![0, 1, 2, 3]], false).unwrap().indices.len(), 6);
        assert_eq!(from_faces(&v, &[vec![0, 1, 9]], false).unwrap_err().code, "bad_mesh");
        assert_eq!(from_faces(&v, &[vec![0, 1]], false).unwrap_err().code, "bad_mesh");
    }
}
