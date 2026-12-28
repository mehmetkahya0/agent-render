//! Booleans in the target's local frame. The original meshes remain immutable
//! (other nodes may instance them) until a non-empty replacement is ready.
use crate::{Error, Primitive, Result};
use glam::{Mat4, Vec3};
use manifold_rust::{
    manifold::Manifold,
    types::{Error as MeshError, MeshGL},
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    Difference,
    Union,
    Intersection,
}

// Three position channels, three normal channels and two UV pairs. Even a
// flat, untextured part needs the same stride as its counterpart at a seam.
const STRIDE: usize = 10;

fn solid(parts: &[Primitive], matrix: Mat4, first_id: u32, label: &str) -> Result<Manifold> {
    let det = matrix.determinant();
    if !matrix.is_finite() || !det.is_finite() || det == 0.0 {
        return Err(Error::new(
            "bad_value",
            format!("{label} has a singular transform"),
        ));
    }
    let normal = matrix.inverse().transpose();
    let mut data = MeshGL {
        num_prop: STRIDE as u32,
        ..Default::default()
    };
    for (part, p) in parts.iter().enumerate() {
        if p.indices.is_empty() {
            continue;
        }
        let offset = data.num_vert() as u32;
        data.run_index.push(data.tri_verts.len() as u32);
        data.run_original_id.push(first_id + part as u32);
        for (i, pos) in p.positions.iter().enumerate() {
            let q = matrix.transform_point3(Vec3::from(*pos));
            let n = p.normals.as_ref().map_or(Vec3::ZERO, |v| {
                normal.transform_vector3(v[i].into()).normalize_or_zero()
            });
            data.vert_properties.extend(q.to_array());
            data.vert_properties.extend(n.to_array());
            for uv in &p.uv {
                data.vert_properties
                    .extend(uv.as_ref().map_or([0.0; 2], |v| v[i]));
            }
        }
        for &tri in p.indices.as_chunks::<3>().0 {
            let mut t = tri;
            if det < 0.0 {
                t.swap(1, 2);
            }
            data.tri_verts.extend(t.map(|i| offset + i));
        }
    }
    if !data.vert_properties.iter().all(|x| x.is_finite()) {
        return Err(Error::new(
            "bad_mesh",
            format!("{label} contains non-finite values"),
        ));
    }
    // Merge geometric duplicates, not property duplicates. glTF splits vertices
    // at hard edges, UV seams and material boundaries.
    data.merge();
    let mesh = Manifold::from_mesh_gl(&data);
    if mesh.status() != MeshError::NoError {
        return Err(Error::new(
            "not_solid",
            format!(
                "{label} must be a closed manifold with outward-facing triangles ({})",
                mesh.status()
            ),
        ));
    }
    if mesh.is_empty() || mesh.volume() <= 0.0 {
        return Err(Error::new(
            "not_solid",
            format!("{label} has no positive volume; check face winding and mesh thickness"),
        ));
    }
    Ok(mesh)
}

pub fn boolean(
    target: &[Primitive],
    tool: &[Primitive],
    tool_to_target: Mat4,
    op: Operation,
) -> Result<Vec<Primitive>> {
    // No mutation crosses this boundary. A kernel failure shouldn't kill the
    // daemon or the agent's other work in memory.
    std::panic::catch_unwind(|| {
        let first = Manifold::reserve_ids((target.len() + tool.len()) as u32);
        let a = solid(target, Mat4::IDENTITY, first, "target")?;
        let b = solid(tool, tool_to_target, first + target.len() as u32, "tool")?;
        let result = match op {
            Operation::Difference => a.difference(&b),
            Operation::Union => a.union(&b),
            Operation::Intersection => a.intersection(&b),
        };
        if result.status() != MeshError::NoError {
            return Err(Error::new("boolean_failed", result.status().to_string()));
        }
        if result.is_empty() || result.volume() <= 0.0 {
            return Err(Error::new(
                "empty_result",
                "no solid would remain; scene unchanged",
            ));
        }
        // Normal property zero. Manifold interpolates the channels at the new
        // vertices, normalizes, and reverses normals on subtracted surfaces.
        let mesh = result.get_mesh_gl(0);
        let mut out: Vec<Primitive> = Vec::new();
        let mut slots = HashMap::new();
        let mut vertices = HashMap::new();
        let cut_material = target
            .iter()
            .find(|p| !p.indices.is_empty())
            .and_then(|p| p.material);
        for (range, original) in mesh.run_index.windows(2).zip(&mesh.run_original_id) {
            if range[0] == range[1] {
                continue; // empty run: this source contributed no surface
            }
            let id = (original - first) as usize;
            let (src, material) = if id < target.len() {
                (&target[id], target[id].material)
            } else {
                (&tool[id - target.len()], cut_material)
            };
            // Keep the number of engine meshes small across repeated booleans.
            let uv = src.uv.each_ref().map(Option::is_some);
            let layout = (material, src.normals.is_some(), uv);
            let slot = *slots.entry(layout).or_insert_with(|| {
                out.push(Primitive {
                    material,
                    normals: src.normals.as_ref().map(|_| Vec::new()),
                    uv: uv.map(|present| present.then(Vec::new)),
                    ..Default::default()
                });
                out.len() - 1
            });
            let p = &mut out[slot];
            for &index in &mesh.tri_verts[range[0] as usize..range[1] as usize] {
                let v = *vertices.entry((slot, index)).or_insert_with(|| {
                    let start = index as usize * STRIDE;
                    let row = &mesh.vert_properties[start..start + STRIDE];
                    p.positions.push([row[0], row[1], row[2]]);
                    if let Some(n) = &mut p.normals {
                        n.push([row[3], row[4], row[5]]);
                    }
                    for (i, uv) in p.uv.iter_mut().enumerate() {
                        if let Some(uv) = uv {
                            uv.push([row[6 + 2 * i], row[7 + 2 * i]]);
                        }
                    }
                    p.positions.len() as u32 - 1
                });
                p.indices.push(v);
            }
        }
        if out.is_empty() {
            return Err(Error::new(
                "empty_result",
                "no solid would remain; scene unchanged",
            ));
        }
        Ok(out)
    })
    .map_err(|_| {
        Error::new(
            "boolean_failed",
            "geometry operation failed; check mesh topology",
        )
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::*;
    use std::f64::consts::PI;

    fn volume(parts: &[Primitive]) -> f64 {
        solid(
            parts,
            Mat4::IDENTITY,
            Manifold::reserve_ids(parts.len() as u32),
            "test",
        )
        .unwrap()
        .volume()
    }

    fn near(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() < tolerance,
            "{actual} vs {expected}"
        );
    }

    #[test]
    fn all_shapes_are_watertight_including_uv_seams() {
        near(volume(&[cube([1.0, 2.0, 3.0])]), 6.0, 1e-6);
        near(volume(&[sphere(1.0)]), PI * 4.0 / 3.0, 0.008);
        near(volume(&[cylinder(1.0, 0.0, 3.0)]), PI, 0.004);
        near(volume(&[torus(2.0, 0.5)]), PI * PI, 0.04);
        near(volume(&[cube([0.00001; 3])]), 1e-15, 1e-20);
    }

    #[test]
    fn bevels_are_closed_keep_size_and_refine_toward_analytic_volume() {
        for n in [1, 2, 3, 4, 9, 32] {
            let rounded = beveled_cube([2.0; 3], 0.5, n).unwrap();
            let rim = beveled_cylinder(1.0, 2.0, 0.2, n).unwrap();
            for p in [&rounded, &rim] {
                assert_eq!(p.bounds(), Some((Vec3::NEG_ONE, Vec3::ONE)));
                let v = volume(std::slice::from_ref(p));
                assert!((4.0..8.0).contains(&v), "{n}: {v}");
            }
            if n == 32 {
                // 1 core + 6 faces + 12 quarter-cylinders + 8 spherical octants.
                near(volume(&[rounded]), 1.0 + 3.0 + 0.75 * PI + PI / 6.0, 0.003);
            }
        }
        assert!(beveled_cube([1.0; 3], 0.5, 2).is_err());
        assert!(beveled_cylinder(1.0, 0.2, 0.3, 2).is_err());
    }

    #[test]
    fn coplanar_booleans_and_mirrored_tool() {
        let p = [cube([1.0; 3])];
        let t = Mat4::from_translation(Vec3::X * 0.5) * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
        for (op, expected) in [
            (Operation::Difference, 0.5),
            (Operation::Intersection, 0.5),
            (Operation::Union, 1.5),
        ] {
            let parts = boolean(&p, &p, t, op).unwrap();
            near(volume(&parts), expected, 1e-6);
        }
    }

    #[test]
    fn repeated_rounded_cuts_preserve_normals_texture_coordinates_and_material() {
        let mut part = beveled_cube([3.0, 1.0, 1.0], 0.1, 3).unwrap();
        part.material = Some(17);
        let mut parts = vec![part];
        let bit = [beveled_cylinder(0.25, 2.0, 0.05, 4).unwrap()];
        let start = volume(&parts);
        for x in [-1.0, 0.0, 1.0] {
            let t = Mat4::from_translation(Vec3::X * x);
            parts = boolean(&parts, &bit, t, Operation::Difference).unwrap();
            assert_eq!(parts.len(), 1);
            let p = &parts[0];
            assert_eq!(p.material, Some(17));
            assert_eq!(p.uv[0].as_ref().unwrap().len(), p.positions.len());
            let normals = p.normals.as_ref().unwrap();
            let mut bore = 0;
            for (i, pos) in p.positions.iter().enumerate() {
                let radial = Vec3::new(pos[0] - x, 0.0, pos[2]);
                let n = Vec3::from(normals[i]);
                if radial.length() < 0.26 && n.y.abs() < 0.1 {
                    assert!(
                        n.dot(radial) < -0.24,
                        "bore normal {n} points away from centre at {pos:?}"
                    );
                    bore += 1;
                }
            }
            assert!(bore > 48);
        }
        near(volume(&parts), start - 3.0 * PI * 0.25f64.powi(2), 0.001);
    }

    #[test]
    fn flat_shaded_custom_mesh_and_split_material_runs() {
        let mut a = cube([1.0; 3]);
        let mut b = a.clone();
        a.indices.truncate(18);
        b.indices.drain(..18);
        a.material = Some(1);
        b.material = Some(2);
        let tetra = from_faces(
            &[
                [0.0; 3],
                [0.25, 0.0, 0.0],
                [0.0, 0.25, 0.0],
                [0.0, 0.0, 0.25],
            ],
            &[vec![0, 2, 1], vec![0, 1, 3], vec![0, 3, 2], vec![1, 2, 3]],
            false,
        )
        .unwrap();
        let parts = boolean(&[a, b], &[tetra], Mat4::IDENTITY, Operation::Difference).unwrap();
        assert_eq!(parts.len(), 3);
        assert!(
            parts
                .iter()
                .any(|p| p.normals.is_none() && p.material == Some(1))
        );
        assert!(parts.iter().any(|p| p.material == Some(2)));
        near(volume(&parts), 1.0 - 0.25f64.powi(3) / 6.0, 1e-6);
    }

    #[test]
    fn reject_open_mesh_empty_result_and_degenerate_transform() {
        let p = [cube([1.0; 3])];
        let op = Operation::Difference;
        assert_eq!(
            boolean(&p, &[plane([1.0; 2])], Mat4::IDENTITY, op)
                .unwrap_err()
                .code,
            "not_solid"
        );
        assert_eq!(
            boolean(&p, &p, Mat4::IDENTITY, op).unwrap_err().code,
            "empty_result"
        );
        assert_eq!(
            boolean(&p, &p, Mat4::ZERO, op).unwrap_err().code,
            "bad_value"
        );
    }
}
