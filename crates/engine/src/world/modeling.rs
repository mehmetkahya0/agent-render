//! Scene edits that change topology or object identity.
use super::*;
use glam::DMat4;
use scene::modeling::{Operation, boolean};
use std::collections::HashSet;

impl World {
    pub fn copy(&mut self, mut a: Args, cycles: &Cycles) -> Result<Value> {
        let target = self.find(&a.required("target")?)?;
        let recursive = a.boolean("recursive")?.unwrap_or(false);
        let mut node = self.items[target].node.clone();
        if let Some(name) = a.string("name")? {
            node.name = name;
        }
        self.edit_transform(&mut a, node.parent, &mut node.local)?;
        a.finish()?;
        let id = self.add_node(node, self.items[target].material);
        self.upload(id, cycles)?;
        if recursive {
            // The new root is also the end of the original range. Only
            // visit nodes whose parent was already cloned in this call.
            let mut copies = HashMap::from([(target, id)]);
            for src in target + 1..id {
                let item = &self.items[src];
                let Some(parent) = item.node.parent.and_then(|p| copies.get(&p)) else {
                    continue;
                };
                let mut child = item.node.clone();
                child.parent = Some(*parent);
                let dst = self.add_node(child, item.material);
                self.upload(dst, cycles)?;
                copies.insert(src, dst);
            }
        }
        let mut info = self.describe(id);
        info["copied"] = json!(self.items.len() - id);
        Ok(info)
    }

    fn require_leaf(&self, id: usize) -> Result<()> {
        if self.items.iter().any(|i| i.node.parent == Some(id)) {
            return Err(Error::new(
                "has_children",
                format!(
                    "{} has children; use recursive=true for remove, keep_tool=true for boolean",
                    self.items[id].node.name
                ),
            ));
        }
        Ok(())
    }

    fn free_mesh(&mut self, mesh: usize) {
        self.meshes[mesh] = MeshSlot {
            prims: Vec::new(),
            bounds: None,
        };
        self.free_meshes.push(mesh);
    }

    /// Parents always precede children. Mark the subtree and record surviving
    /// IDs in one pass, then rebuild parent links, camera and name lookup.
    fn remove_subtree(&mut self, root: usize, cycles: &Cycles) -> Result<usize> {
        let mut renumber = vec![None; self.items.len()];
        let mut alive = 0;
        let mut meshes = HashSet::new();
        for id in 0..self.items.len() {
            let node = &self.items[id].node;
            if id != root && node.parent.is_none_or(|p| renumber[p].is_some()) {
                renumber[id] = Some(alive);
                alive += 1;
                continue;
            }
            meshes.extend(node.mesh);
            if self.items[id].light_id >= 0 {
                cycles.light_remove(self.items[id].light_id)?;
            }
            for (key, object) in std::mem::take(&mut self.items[id].parts) {
                cycles.object_remove(object)?;
                self.release(key, cycles)?;
            }
        }
        let count = renumber.len() - alive;
        self.names.clear();
        self.camera = self.camera.and_then(|c| renumber[c]);
        let mut ids = renumber.iter();
        self.items.retain_mut(|item| {
            let Some(id) = *ids.next().unwrap() else {
                return false;
            };
            item.node.parent = item.node.parent.and_then(|p| renumber[p]);
            self.names.insert(item.node.name.clone(), id);
            true
        });
        if self.camera.is_none() {
            self.camera = self.items.iter().position(|i| i.node.camera.is_some());
        }
        for mesh in self.items.iter().filter_map(|i| i.node.mesh) {
            meshes.remove(&mesh);
        }
        for mesh in meshes {
            self.free_mesh(mesh);
        }
        Ok(count)
    }

    pub fn remove(&mut self, mut a: Args, cycles: &Cycles) -> Result<Value> {
        let target = a.required("target")?;
        let id = self.find(&target)?;
        let recursive = a.boolean("recursive")?.unwrap_or(false);
        a.finish()?;
        if !recursive {
            self.require_leaf(id)?;
        }
        let count = self.remove_subtree(id, cycles)?;
        Ok(json!({"target": target, "removed": count}))
    }

    // Use double precision to cancel any large shared parent translation.
    fn precise_world(&self, id: usize) -> DMat4 {
        self.lineage(id).fold(DMat4::IDENTITY, |m, i| {
            self.items[i].node.local.matrix().as_dmat4() * m
        })
    }

    pub fn boolean(
        &mut self,
        mut a: Args,
        cycles: &Cycles,
        warnings: &mut Vec<Warning>,
    ) -> Result<Value> {
        let name = a.required("target")?;
        let tool_name = a.required("tool")?;
        let target = self.find(&name)?;
        let tool = self.find(&tool_name)?;
        let operation = a
            .string("operation")?
            .unwrap_or_else(|| "difference".into());
        let op = match operation.as_str() {
            "difference" => Operation::Difference,
            "union" => Operation::Union,
            "intersection" => Operation::Intersection,
            _ => {
                return Err(Error::new(
                    "bad_value",
                    "operation must be difference, union or intersection",
                ));
            }
        };
        let keep = a.boolean("keep_tool")?.unwrap_or(false);
        a.finish()?;
        if target == tool {
            return Err(Error::new("bad_value", "target and tool must differ"));
        }
        if !keep {
            self.require_leaf(tool)?;
        }
        let mesh = |id: usize| {
            let node = &self.items[id].node;
            node.mesh
                .ok_or_else(|| Error::new("bad_value", format!("{} must be a mesh", node.name)))
        };
        let (old, cutter) = (mesh(target)?, mesh(tool)?);
        let frame = self.precise_world(target);
        if frame.determinant() == 0.0 {
            return Err(Error::new("bad_value", "target has a singular transform"));
        }
        let transform = (frame.inverse() * self.precise_world(tool)).as_mat4();
        let result = boolean(
            &self.meshes[old].prims,
            &self.meshes[cutter].prims,
            transform,
            op,
        )?;
        let triangles: usize = result.iter().map(|p| p.indices.len() / 3).sum();
        let new = self.add_mesh(result);
        self.items[target].node.mesh = Some(new);
        self.upload(target, cycles)?;
        if !self.items.iter().any(|i| i.node.mesh == Some(old)) {
            self.free_mesh(old);
        }
        let mut info = self.describe(target);
        info["triangles"] = json!(triangles);
        info["operation"] = json!(operation);
        info["tool_removed"] = json!(!keep);
        if !keep {
            self.remove_subtree(tool, cycles)?;
        }
        if let Some(warning) = self.missing_uv() {
            warnings.push(warning);
        }
        Ok(info)
    }
}
