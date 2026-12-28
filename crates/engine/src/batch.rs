//! One optional user checkpoint. Batch rollback uses a separate short-lived snapshot.
use super::{Args, Engine, Error, Result, Warning, spec};
use scene::Document;
use serde_json::{Value, json};
use std::path::Path;

fn steps(a: &mut Args) -> Result<Vec<(String, Value)>> {
    let Some(Value::Array(steps)) = a.take("steps") else {
        return Err(Error::new("bad_value", "steps must be an array"));
    };
    if !(1..=512).contains(&steps.len()) {
        return Err(Error::new("bad_value", "expected 1 to 512 steps"));
    }
    steps
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let mut step = Args::new(v)?;
            let name = step.required("command")?;
            let args = step.take("args").unwrap_or_else(|| json!({}));
            step.finish()?;
            if !spec::batch_allowed(&name) || !args.is_object() {
                return Err(Error::new(
                    "bad_step",
                    format!("step {}: invalid command {name} or args", i + 1),
                ));
            }
            Ok((name, args))
        })
        .collect()
}

impl Engine {
    pub(super) fn clear(&mut self, mut a: Args) -> Result<Value> {
        if a.boolean("confirm")? != Some(true) {
            return Err(Error::new(
                "confirmation_required",
                "reset requires confirm=true",
            ));
        }
        a.finish()?;
        self.reset()?;
        Ok(self.world.summary())
    }

    pub(super) fn checkpoint(&mut self, mut a: Args) -> Result<Value> {
        a.finish()?;
        self.checkpoint = Some(self.world.document());
        Ok(self.world.summary())
    }

    pub(super) fn replace_scene(&mut self, doc: Document) -> Result<()> {
        self.reset()?;
        if let Err(e) = self.world.load(doc, &self.cycles) {
            self.reset()?;
            return Err(e);
        }
        Ok(())
    }

    pub(super) fn restore(&mut self, mut a: Args) -> Result<Value> {
        a.finish()?;
        let doc = self
            .checkpoint
            .clone()
            .ok_or_else(|| Error::new("no_checkpoint", "call checkpoint first"))?;
        self.replace_scene(doc)?;
        Ok(self.world.summary())
    }

    pub(super) fn batch(
        &mut self,
        mut a: Args,
        cwd: &Path,
        warnings: &mut Vec<Warning>,
    ) -> Result<Value> {
        let rollback = a.boolean("rollback")?.unwrap_or(true);
        let compact = a.boolean("compact")?.unwrap_or(false);
        let steps = steps(&mut a)?;
        a.finish()?;
        let snapshot = (rollback
            && steps.iter().any(|(cmd, _)| {
                matches!(
                    cmd.as_str(),
                    "create" | "open" | "set" | "copy" | "remove" | "boolean" | "reset"
                )
            }))
        .then(|| self.world.document());
        let count = steps.len();
        let mut results = Vec::with_capacity(if compact { 1 } else { count });
        let mut path = None;
        for (i, (name, args)) in steps.into_iter().enumerate() {
            let mut reply = self.run(&name, args, cwd);
            if reply["ok"] != true {
                let err = &reply["error"];
                let reason = format!(
                    "step {} ({name}): {}: {}",
                    i + 1,
                    err["code"].as_str().unwrap_or("error"),
                    err["message"].as_str().unwrap_or("")
                );
                let state = if let Some(doc) = snapshot {
                    self.replace_scene(doc).map_err(|e| {
                        Error::new("rollback_failed", format!("{reason}; restore failed: {e}"))
                    })?;
                    "scene restored; render history cleared"
                } else if rollback {
                    "scene unchanged"
                } else {
                    "earlier steps retained"
                };
                return Err(Error::new(
                    "batch_failed",
                    format!("{reason}; {state}; written files remain"),
                ));
            }
            if let Some(list) = reply["warnings"].as_array() {
                for warning in list.iter().take(10) {
                    warnings.push(Warning::new(
                        "step_warning",
                        format!(
                            "step {} ({name}): {}: {}",
                            i + 1,
                            warning["code"].as_str().unwrap_or(""),
                            warning["message"].as_str().unwrap_or("")
                        ),
                    ));
                }
            }
            let result = reply["result"].take();
            path = matches!(name.as_str(), "render" | "views" | "diff")
                .then(|| result["path"].clone());
            if !compact || i + 1 == count {
                results.push(result);
            }
        }
        let mut out = json!({"count":count});
        out["results"] = Value::Array(results);
        if let Some(path) = path {
            out["path"] = path;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_validates_before_dispatch() {
        for bad in [
            json!([]),
            json!([{"command":"batch"}]),
            json!([{"command":"stop"}]),
            json!([{"command":"set","args":"not an object"}]),
            json!([{"command":"open","arg":{}}]),
        ] {
            assert!(steps(&mut Args::new(json!({"steps":bad})).unwrap()).is_err());
        }
        assert!(steps(&mut Args::new(json!({"steps":[{"command":"status"}]})).unwrap()).is_ok());
    }
}
