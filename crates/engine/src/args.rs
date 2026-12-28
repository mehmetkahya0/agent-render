//! Strict request arguments: every unknown or malformed field is an error the agent can fix.
use glam::{EulerRot, Quat, Vec3};
use scene::{Error, Result};
use serde_json::{Map, Value};

pub struct Args {
    map: Map<String, Value>,
    known: Vec<&'static str>,
}

fn wrong(key: &str, expected: &str, got: &Value) -> Error {
    Error::new("bad_value", format!("{key} must be {expected}, got {got}"))
}

impl Args {
    pub fn new(value: Value) -> Result<Self> {
        match value {
            Value::Object(map) => Ok(Self {
                map,
                known: Vec::new(),
            }),
            Value::Null => Ok(Self {
                map: Map::new(),
                known: Vec::new(),
            }),
            other => Err(wrong("arguments", "a JSON object", &other)),
        }
    }

    pub fn take(&mut self, key: &'static str) -> Option<Value> {
        self.known.push(key);
        self.map.remove(key)
    }

    pub fn string(&mut self, key: &'static str) -> Result<Option<String>> {
        match self.take(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if !s.is_empty() && !s.contains('\0') => Ok(Some(s)),
            Some(v) => Err(wrong(key, "a non-empty string", &v)),
        }
    }

    pub fn required(&mut self, key: &'static str) -> Result<String> {
        self.string(key)?
            .ok_or_else(|| Error::new("missing_field", format!("{key} is required")))
    }

    pub fn number(&mut self, key: &'static str, min: f32, max: f32) -> Result<Option<f32>> {
        let Some(v) = self.take(key) else {
            return Ok(None);
        };
        match v.as_f64().map(|x| x as f32) {
            Some(x) if x.is_finite() && (min..=max).contains(&x) => Ok(Some(x)),
            _ => Err(wrong(key, &format!("a number from {min} to {max}"), &v)),
        }
    }

    pub fn integer(&mut self, key: &'static str, min: i64, max: i64) -> Result<Option<i32>> {
        let Some(v) = self.take(key) else {
            return Ok(None);
        };
        match v.as_i64() {
            Some(x) if (min..=max).contains(&x) => Ok(Some(x as i32)),
            _ => Err(wrong(key, &format!("an integer from {min} to {max}"), &v)),
        }
    }

    pub fn boolean(&mut self, key: &'static str) -> Result<Option<bool>> {
        let Some(v) = self.take(key) else {
            return Ok(None);
        };
        v.as_bool()
            .map(Some)
            .ok_or_else(|| wrong(key, "true or false", &v))
    }

    pub fn floats<const N: usize>(&mut self, key: &'static str) -> Result<Option<[f32; N]>> {
        let Some(v) = self.take(key) else {
            return Ok(None);
        };
        let parsed = v.as_array().filter(|a| a.len() == N).map(|a| {
            a.iter()
                .map(|x| x.as_f64().map_or(f32::NAN, |x| x as f32))
                .collect::<Vec<_>>()
        });
        match parsed {
            Some(a) if a.iter().all(|x| x.is_finite()) => Ok(Some(std::array::from_fn(|i| a[i]))),
            _ => Err(wrong(key, &format!("{N} numbers"), &v)),
        }
    }

    pub fn point(&mut self, key: &'static str) -> Result<Option<Vec3>> {
        Ok(self.floats::<3>(key)?.map(Vec3::from))
    }

    /// XYZ Euler angles in degrees.
    pub fn rotation(&mut self, key: &'static str) -> Result<Option<Quat>> {
        Ok(self.floats::<3>(key)?.map(|r| {
            let [x, y, z] = r.map(f32::to_radians);
            Quat::from_euler(EulerRot::ZYX, z, y, x)
        }))
    }

    /// A single number or three.
    pub fn scale(&mut self, key: &'static str) -> Result<Option<Vec3>> {
        let scale = match self.map.get(key).and_then(Value::as_f64) {
            Some(x) => {
                self.take(key);
                Some(Vec3::splat(x as f32))
            }
            None => self.point(key)?,
        };
        match scale {
            Some(s) if !s.is_finite() || s.to_array().contains(&0.0) => {
                Err(Error::new("bad_value", format!("{key} must not contain 0")))
            }
            s => Ok(s),
        }
    }

    /// Linear RGB numbers or "#rrggbb", which is read as sRGB.
    pub fn color(&mut self, key: &'static str) -> Result<Option<[f32; 3]>> {
        if let Some(Value::String(s)) = self.map.get(key) {
            let hex = s
                .strip_prefix('#')
                .filter(|h| h.len() == 6 && h.is_ascii())
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .ok_or_else(|| {
                    wrong(
                        key,
                        "3 linear numbers or \"#rrggbb\"",
                        &Value::String(s.clone()),
                    )
                })?;
            self.take(key);
            return Ok(Some([16, 8, 0].map(|shift| {
                let v = (hex >> shift & 255) as f32 / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            })));
        }
        let color = self.floats::<3>(key)?;
        if color.is_some_and(|c| c.iter().any(|v| *v < 0.0)) {
            return Err(Error::new(
                "bad_value",
                format!("{key} must not be negative"),
            ));
        }
        Ok(color)
    }

    /// Must be called before anything is changed.
    pub fn finish(&mut self) -> Result<()> {
        let Some(unknown) = self.map.keys().next() else {
            return Ok(());
        };
        let mut known = self.known.clone();
        known.sort_unstable();
        known.dedup();
        Err(Error::new(
            "unknown_field",
            format!(
                "{unknown} is not valid here; accepted: {}",
                known.join(", ")
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strict_parsing() {
        let mut a = Args::new(json!({"color": "#ff0000", "n": 3, "typo": 1, "scale": 2})).unwrap();
        assert_eq!(a.color("color").unwrap(), Some([1.0, 0.0, 0.0]));
        assert_eq!(a.number("n", 0.0, 2.0).unwrap_err().code, "bad_value");
        assert_eq!(a.scale("scale").unwrap(), Some(Vec3::splat(2.0)));
        let e = a.finish().unwrap_err();
        assert!(e.code == "unknown_field" && e.message.contains("typo"));
    }

    #[test]
    fn rotation_is_applied_x_then_y_then_z() {
        let mut a = Args::new(json!({"r": [90, 90, 0]})).unwrap();
        let q = a.rotation("r").unwrap().unwrap();
        // X turns +Y into +Z, then Y turns +Z into +X.
        assert!((q * Vec3::Y).abs_diff_eq(Vec3::X, 1e-5));
    }
}
