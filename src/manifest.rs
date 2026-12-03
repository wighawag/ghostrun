//! A package's `package.json`: its scripts and the `npm_package_*` variables pnpm
//! derives from it (spec 2.4, `@pnpm/npm-lifecycle`'s `makeEnv`).

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub struct Manifest {
    pub path: PathBuf,
    pub json: Map<String, Value>,
}

impl Manifest {
    pub fn load(dir: &Path) -> Result<Manifest, String> {
        let path = dir.join("package.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("cannot parse {}: {e}", path.display()))?;
        match json {
            Value::Object(json) => Ok(Manifest { path, json }),
            _ => Err(format!("{} is not a JSON object", path.display())),
        }
    }

    /// The scripts, in file order, string values only.
    pub fn scripts(&self) -> Vec<(&str, &str)> {
        match self.json.get("scripts") {
            Some(Value::Object(m)) => m
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.as_str(), s)))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn script(&self, name: &str) -> Option<&str> {
        self.json.get("scripts")?.get(name)?.as_str()
    }

    /// `npm_package_*`: only `name`, `version`, `config`, `engines` and `bin` (nested
    /// objects and arrays flattened, keys starting with `_` skipped).
    pub fn package_env(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (k, v) in &self.json {
            if k.starts_with('_')
                || !matches!(
                    k.as_str(),
                    "name" | "version" | "config" | "engines" | "bin"
                )
            {
                continue;
            }
            flatten(&env_key("npm_package_", k), v, &mut out);
        }
        out
    }
}

/// `(prefix + key).replace(/[^a-zA-Z0-9_]/g, "_")`, per UTF-16 unit as in JavaScript.
fn env_key(prefix: &str, key: &str) -> String {
    let mut s = String::from(prefix);
    for c in key.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            s.push(c);
        } else {
            for _ in 0..c.len_utf16() {
                s.push('_');
            }
        }
    }
    s
}

fn flatten(key: &str, v: &Value, out: &mut Vec<(String, String)>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if !k.starts_with('_') {
                    flatten(&env_key(&format!("{key}_"), k), v, out);
                }
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                flatten(&format!("{key}_{i}"), v, out);
            }
        }
        _ => {
            let s = js_string(v);
            let s = if s.contains('\n') {
                serde_json::to_string(&s).expect("a string serialises")
            } else {
                s
            };
            out.push((key.to_string(), s));
        }
    }
}

/// JavaScript's `String(value)` for a JSON scalar.
fn js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                n.to_string()
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                if f.fract() == 0.0 && f.abs() < 1e21 {
                    format!("{}", f as i128)
                } else {
                    format!("{f}")
                }
            }
        }
        Value::Array(_) | Value::Object(_) => unreachable!("flattened"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(json: &str) -> Vec<(String, String)> {
        let json = match serde_json::from_str(json).unwrap() {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        let mut v = Manifest {
            path: PathBuf::new(),
            json,
        }
        .package_env();
        v.sort();
        v
    }

    #[test]
    fn exports_only_the_five_fields() {
        let env = env_of(
            r#"{"name":"@x/a","version":"1.0.0","description":"no","_id":"no","dependencies":{"a":"1"},
                "bin":{"a-b":"x.js"},"engines":{"node":">=20"},
                "config":{"port":"8000","n":5,"f":1.5,"t":true,"nul":null,"multi":"a\nb","list":["x","y"],"deep":{"k-k":"v","_skip":"no"},"e":""}}"#,
        );
        let want: Vec<(String, String)> = [
            ("npm_package_bin_a_b", "x.js"),
            ("npm_package_config_deep_k_k", "v"),
            ("npm_package_config_e", ""),
            ("npm_package_config_f", "1.5"),
            ("npm_package_config_list_0", "x"),
            ("npm_package_config_list_1", "y"),
            ("npm_package_config_multi", "\"a\\nb\""),
            ("npm_package_config_n", "5"),
            ("npm_package_config_nul", "null"),
            ("npm_package_config_port", "8000"),
            ("npm_package_config_t", "true"),
            ("npm_package_engines_node", ">=20"),
            ("npm_package_name", "@x/a"),
            ("npm_package_version", "1.0.0"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        assert_eq!(env, want);
    }

    #[test]
    fn string_bin() {
        assert_eq!(
            env_of(r#"{"bin":"./cli.js"}"#),
            vec![("npm_package_bin".into(), "./cli.js".into())]
        );
    }
}
