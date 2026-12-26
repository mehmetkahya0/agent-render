//! Basic shapes, Y up and centred on the origin.
use crate::{Error, Primitive, Result};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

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
        if face.length_squared() < 1e-20 {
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
                let (s, c) = (i as f32 / segments as f32 * TAU).sin_cos();
                self.vertex(Vec3::new(c * radius, y, s * radius), n, [0.5 + c / 2.0, 0.5 + s / 2.0])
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

pub fn plane(size: [f32; 2]) -> Primitive {
    let mut b = Builder::default();
    b.grid(1, 1, |u, v| (Vec3::new((u - 0.5) * size[0], 0.0, (0.5 - v) * size[1]), Vec3::Y));
    b.finish()
}

pub fn sphere(radius: f32) -> Primitive {
    let mut b = Builder::default();
    b.grid(96, 48, |u, v| {
        let ((st, ct), (sp, cp)) = ((u * TAU).sin_cos(), ((v - 0.5) * PI).sin_cos());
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
        let (s, c) = (u * TAU).sin_cos();
        let r = bottom + (top - bottom) * v;
        (Vec3::new(s * r, (v - 0.5) * height, c * r), Vec3::new(s, slope, c))
    });
    b.disc(-height / 2.0, bottom, -1.0, 96);
    if top > 0.0 {
        b.disc(height / 2.0, top, 1.0, 96);
    }
    b.finish()
}

pub fn torus(radius: f32, tube: f32) -> Primitive {
    let mut b = Builder::default();
    b.grid(128, 48, |u, v| {
        let ((s, c), (sv, cv)) = ((u * TAU).sin_cos(), (v * TAU).sin_cos());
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
