//! The environment of a script stage (spec 3.3).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// An ordered environment. Names compare exactly on Unix and case-insensitively on
/// Windows, as the OS does.
#[derive(Clone, Debug, Default)]
pub struct Env {
    vars: Vec<(OsString, OsString)>,
}

fn same_name(a: &OsStr, b: &OsStr) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

impl Env {
    pub fn from_process() -> Env {
        Env {
            vars: std::env::vars_os().collect(),
        }
    }

    pub fn get(&self, name: &str) -> Option<&OsStr> {
        self.vars
            .iter()
            .find(|(k, _)| same_name(k, OsStr::new(name)))
            .map(|(_, v)| v.as_os_str())
    }

    pub fn set(&mut self, name: impl Into<OsString>, value: impl Into<OsString>) {
        let name = name.into();
        let value = value.into();
        if let Some(slot) = self.vars.iter_mut().find(|(k, _)| same_name(k, &name)) {
            slot.1 = value;
        } else {
            self.vars.push((name, value));
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&OsStr) -> bool) {
        self.vars.retain(|(k, _)| keep(k));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        self.vars
            .iter()
            .map(|(k, v)| (k.as_os_str(), v.as_os_str()))
    }

    /// The name the PATH variable has here (`PATH`; on Windows usually `Path`).
    pub fn path_name(&self) -> OsString {
        self.vars
            .iter()
            .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("PATH"))
            .map(|(k, _)| k.clone())
            .unwrap_or_else(|| OsString::from("PATH"))
    }

    pub fn path(&self) -> Option<&OsStr> {
        let name = self.path_name();
        self.vars
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_os_str())
    }
}

/// What pnpm removes from the inherited environment (`makeEnv`): every
/// `npm_package_*`, the `npm_config_` / `pnpm_config_` names continuing with `/`,
/// `@` or `_` or containing `:_`, and on Unix any other-case spelling of `PATH`.
pub fn strip_inherited(env: &mut Env) {
    let path_name = if cfg!(windows) {
        env.path_name()
    } else {
        OsString::from("PATH")
    };
    env.retain(|k| {
        let k = k.to_string_lossy();
        if k.starts_with("npm_package_") {
            return false;
        }
        for prefix in ["npm_config_", "pnpm_config_"] {
            if let Some(rest) = k.strip_prefix(prefix)
                && (rest.starts_with(['/', '@', '_']) || rest.contains(":_"))
            {
                return false;
            }
        }
        !(k.eq_ignore_ascii_case("PATH") && *k != *path_name.to_string_lossy())
    });
}

/// pnpm's `extendPath` without its `node-gyp-bin`: the package's `node_modules/.bin`,
/// for a package inside `node_modules` each enclosing level's `.bin` (deepest first),
/// then the workspace root's `node_modules/.bin`, then the original PATH.
pub fn bin_dirs(pkg_dir: &Path, workspace_root: Option<&Path>) -> Vec<PathBuf> {
    let s = pkg_dir.to_string_lossy().into_owned();
    let parts: Vec<&str> = split_node_modules(&s);
    let mut acc = PathBuf::from(parts[0]);
    let mut levels = Vec::new();
    for p in &parts[1..] {
        levels.push(acc.join("node_modules").join(".bin"));
        acc = acc.join("node_modules").join(p);
    }
    let mut dirs = vec![acc.join("node_modules").join(".bin")];
    dirs.extend(levels.into_iter().rev());
    if let Some(root) = workspace_root {
        dirs.push(root.join("node_modules").join(".bin"));
    }
    dirs
}

/// `wd.split(/[\\/]node_modules[\\/]/)`
fn split_node_modules(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let bytes = s.as_bytes();
    let mut start = 0;
    let mut i = 0;
    let pat = b"node_modules";
    while i < bytes.len() {
        let sep = |b: u8| b == b'/' || b == b'\\';
        if sep(bytes[i])
            && bytes[i + 1..].starts_with(pat)
            && i + 1 + pat.len() < bytes.len()
            && sep(bytes[i + 1 + pat.len()])
        {
            parts.push(&s[start..i]);
            i += 2 + pat.len();
            start = i;
        } else {
            i += 1;
        }
    }
    parts.push(&s[start..]);
    parts
}

pub fn prepend_path(env: &mut Env, dirs: &[PathBuf]) {
    // joined with the separator whatever the paths contain; the original entries
    // already added are dropped (pnpm 11.29; earlier versions kept duplicates)
    let sep = if cfg!(windows) { ";" } else { ":" };
    let name = env.path_name();
    let added: Vec<OsString> = dirs.iter().map(|d| d.clone().into_os_string()).collect();
    let mut parts: Vec<OsString> = added.clone();
    if let Some(orig) = env.path()
        && !orig.is_empty()
    {
        let orig = orig.to_string_lossy().into_owned();
        for entry in orig.split(sep) {
            let entry = OsString::from(entry);
            if !added.contains(&entry) {
                parts.push(entry);
            }
        }
    }
    let mut v = OsString::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            v.push(sep);
        }
        v.push(p);
    }
    env.set(name, v);
}

/// The first `name` (Windows: with an extension of PATHEXT, or `.exe`) in a PATH value.
pub fn which(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let path = path?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| e.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for ext in &exts {
            let f = dir.join(format!("{name}{ext}"));
            if is_executable(&f) {
                return Some(f);
            }
        }
    }
    None
}

/// D10.1: the binary `name` in the bin dirs, first match in their order: an executable
/// file (Windows: `<name>.cmd`, then `<name>.exe`). Only a plain name: never a path.
pub fn find_bin(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return None;
    }
    let exts: &[&str] = if cfg!(windows) {
        &[".cmd", ".exe"]
    } else {
        &[""]
    };
    for dir in dirs {
        for ext in exts {
            let f = dir.join(format!("{name}{ext}"));
            if is_executable(&f) {
                return Some(f);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bin_dirs_of_a_workspace_package() {
        let d = bin_dirs(Path::new("/w/packages/a"), Some(Path::new("/w")));
        assert_eq!(
            d,
            vec![
                PathBuf::from("/w/packages/a/node_modules/.bin"),
                PathBuf::from("/w/node_modules/.bin")
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn bin_dirs_inside_node_modules() {
        let d = bin_dirs(Path::new("/w/node_modules/@s/x/node_modules/y"), None);
        assert_eq!(
            d,
            vec![
                PathBuf::from("/w/node_modules/@s/x/node_modules/y/node_modules/.bin"),
                PathBuf::from("/w/node_modules/@s/x/node_modules/.bin"),
                PathBuf::from("/w/node_modules/.bin"),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn find_bin_in_order_executables_only_plain_names() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = std::env::temp_dir().join(format!("ghostrun-find-bin-{}", std::process::id()));
        let (a, b) = (tmp.join("a"), tmp.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mk = |p: PathBuf, mode: u32| {
            std::fs::write(&p, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mk(a.join("x"), 0o755);
        mk(b.join("x"), 0o755);
        mk(a.join("y"), 0o644);
        mk(b.join("y"), 0o755);
        std::fs::create_dir_all(a.join("d")).unwrap();
        let dirs = vec![a.clone(), b.clone()];
        assert_eq!(find_bin("x", &dirs), Some(a.join("x")));
        assert_eq!(find_bin("y", &dirs), Some(b.join("y")));
        assert_eq!(find_bin("d", &dirs), None);
        assert_eq!(find_bin("none", &dirs), None);
        for bad in ["", ".", "..", "a/x", "./x", "/bin/sh"] {
            assert_eq!(find_bin(bad, &[tmp.clone(), a.clone()]), None, "{bad}");
        }
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn strips_what_pnpm_strips() {
        let mut e = Env::default();
        for k in [
            "npm_package_x",
            "npm_config__auth",
            "npm_config_@s:registry",
            "npm_config_//h/:_authToken",
            "pnpm_config_/x",
            "Path",
            "npm_config_registry",
            "PATH",
            "KEEP",
        ] {
            e.set(k, "v");
        }
        strip_inherited(&mut e);
        let names: Vec<_> = e
            .iter()
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["npm_config_registry", "PATH", "KEEP"]);
    }
}
