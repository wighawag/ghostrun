//! D12 (replacing D8): the pnpm settings that change how `pnpm run` runs a script, read
//! where the pnpm that would run reads them (spec 2.8), and resolved to what ghostrun
//! does: `script-shell`, `node-options` and `enable-pre-post-scripts` are honoured,
//! `shell-emulator` (true, without `script-shell`) is refused, `unsafe-perm` is not a
//! setting of `pnpm run` at all (it passes `unsafePerm: true` whatever the config).
//!
//! Which pnpm: the `packageManager` of the workspace root's `package.json` (else the
//! package's). `pnpm@10` or older reads `.npmrc` files; pnpm 11, or no
//! `packageManager`, ignores these keys in every `.npmrc`.

use crate::env::Env;
use std::path::{Path, PathBuf};

/// What the settings make ghostrun do.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `<shell> -c <line>` instead of `sh -c <line>`
    pub script_shell: Option<String>,
    /// `NODE_OPTIONS` of every stage, replacing the inherited one
    pub node_options: Option<String>,
    /// `false`: no `pre<name>` / `post<name>` stages
    pub pre_post: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            script_shell: None,
            node_options: None,
            pre_post: true,
        }
    }
}

/// The settings, plus notes for the user (an `.npmrc` key pnpm 11 ignores).
#[derive(Debug)]
pub struct Resolved {
    pub settings: Settings,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pnpm {
    /// pnpm 10 or older: `.npmrc` files and `npm_config_*` count
    V10,
    /// pnpm 11 or later, or no `packageManager`
    V11,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Key {
    ScriptShell,
    ShellEmulator,
    PrePost,
    NodeOptions,
}

const KEYS: [Key; 4] = [
    Key::ScriptShell,
    Key::ShellEmulator,
    Key::PrePost,
    Key::NodeOptions,
];

impl Key {
    fn kebab(self) -> &'static str {
        match self {
            Key::ScriptShell => "script-shell",
            Key::ShellEmulator => "shell-emulator",
            Key::PrePost => "enable-pre-post-scripts",
            Key::NodeOptions => "node-options",
        }
    }
    fn camel(self) -> &'static str {
        match self {
            Key::ScriptShell => "scriptShell",
            Key::ShellEmulator => "shellEmulator",
            Key::PrePost => "enablePrePostScripts",
            Key::NodeOptions => "nodeOptions",
        }
    }
    fn snake(self) -> String {
        self.kebab().replace('-', "_")
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Val {
    Bool(bool),
    Str(String),
}

/// Where a value was found, for messages.
#[derive(Debug, Clone)]
struct Found {
    val: Val,
    from: String,
}

/// One source of settings, in a precedence list.
enum Source {
    Ini(PathBuf),
    Yaml(PathBuf),
    /// the global `config.yaml` of pnpm 11, which does not take `enablePrePostScripts`
    GlobalYaml(PathBuf),
    Env(&'static str),
}

pub fn resolve(
    pkg_dir: &Path,
    workspace_root: Option<&Path>,
    env: &Env,
) -> Result<Resolved, String> {
    let pnpm = pnpm_version(workspace_root.unwrap_or(pkg_dir));
    let home = home_dir(env);
    let config_dir = config_dir(env, home.as_deref());
    let mut sources = Vec::new();
    match pnpm {
        Pnpm::V10 => {
            if let Some(root) = workspace_root {
                sources.push(Source::Yaml(root.join("pnpm-workspace.yaml")));
            }
            sources.push(Source::Env("npm_config_"));
            sources.push(Source::Ini(pkg_dir.join(".npmrc")));
            if let Some(root) = workspace_root
                && root != pkg_dir
            {
                sources.push(Source::Ini(root.join(".npmrc")));
            }
            if let Some(home) = &home {
                sources.push(Source::Ini(home.join(".npmrc")));
            }
            if let Some(dir) = &config_dir {
                sources.push(Source::Ini(dir.join("rc")));
            }
        }
        Pnpm::V11 => {
            sources.push(Source::Env("pnpm_config_"));
            if let Some(root) = workspace_root {
                sources.push(Source::Yaml(root.join("pnpm-workspace.yaml")));
            }
            if let Some(dir) = &config_dir {
                sources.push(Source::GlobalYaml(dir.join("config.yaml")));
            }
        }
    }

    // each source read once, then the first that has a key wins
    let mut read: Vec<Vec<(Key, Found)>> = Vec::new();
    for s in &sources {
        read.push(read_source(s, env)?);
    }
    let get = |key: Key| -> Option<Found> {
        read.iter()
            .find_map(|vals| vals.iter().find(|(k, _)| *k == key).map(|(_, f)| f.clone()))
    };

    let mut settings = Settings::default();
    if let Some(Found {
        val: Val::Str(s), ..
    }) = get(Key::ScriptShell)
        && !s.is_empty()
    {
        settings.script_shell = Some(s);
    }
    if let Some(Found {
        val: Val::Str(s), ..
    }) = get(Key::NodeOptions)
        && !s.is_empty()
    {
        settings.node_options = Some(s);
    }
    if let Some(Found {
        val: Val::Bool(false),
        ..
    }) = get(Key::PrePost)
    {
        settings.pre_post = false;
    }
    if let Some(Found {
        val: Val::Bool(true),
        from,
    }) = get(Key::ShellEmulator)
        && settings.script_shell.is_none()
    {
        return Err(format!(
            "{from} sets shell-emulator, which makes pnpm interpret scripts in its own Node process; ghostrun does not implement it (use pnpm for this package)"
        ));
    }

    let mut notes = Vec::new();
    if pnpm == Pnpm::V11 {
        let mut files = vec![pkg_dir.join(".npmrc")];
        if let Some(root) = workspace_root
            && root != pkg_dir
        {
            files.push(root.join(".npmrc"));
        }
        for f in files {
            for (key, found) in read_ini(&f, env) {
                let default = matches!(
                    (key, &found.val),
                    (Key::PrePost, Val::Bool(true)) | (Key::ShellEmulator, Val::Bool(false))
                );
                if !default {
                    notes.push(format!(
                        "{} sets {}, which pnpm 11 ignores in .npmrc (it reads {} in pnpm-workspace.yaml); ignored",
                        f.display(),
                        key.kebab(),
                        key.camel()
                    ));
                }
            }
        }
    }
    Ok(Resolved { settings, notes })
}

/// From the `packageManager` field of `dir`'s `package.json`: `pnpm@<major>...`.
pub fn pnpm_version(dir: &Path) -> Pnpm {
    let major = std::fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|j| j.get("packageManager")?.as_str().map(str::to_string))
        .and_then(|pm| {
            let v = pm.strip_prefix("pnpm@")?;
            let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u32>().ok()
        });
    match major {
        Some(m) if m <= 10 => Pnpm::V10,
        _ => Pnpm::V11,
    }
}

fn home_dir(env: &Env) -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env.get(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// pnpm's `getConfigDir`: `$XDG_CONFIG_HOME/pnpm`, else (macOS)
/// `~/Library/Preferences/pnpm`, (Windows) `%LOCALAPPDATA%/pnpm/config`, else
/// `~/.config/pnpm`.
fn config_dir(env: &Env, home: Option<&Path>) -> Option<PathBuf> {
    let var = |n: &str| env.get(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(x) = var("XDG_CONFIG_HOME") {
        return Some(x.join("pnpm"));
    }
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Preferences/pnpm"));
    }
    if cfg!(windows)
        && let Some(l) = var("LOCALAPPDATA")
    {
        return Some(l.join("pnpm").join("config"));
    }
    home.map(|h| h.join(".config").join("pnpm"))
}

fn read_source(s: &Source, env: &Env) -> Result<Vec<(Key, Found)>, String> {
    Ok(match s {
        Source::Ini(f) => read_ini(f, env),
        Source::Yaml(f) => read_yaml(f, true)?,
        Source::GlobalYaml(f) => read_yaml(f, false)?,
        Source::Env(prefix) => read_env(env, prefix),
    })
}

/// `npm_config_<snake>` / `pnpm_config_<snake>`, the prefix in any case (as pnpm).
fn read_env(env: &Env, prefix: &str) -> Vec<(Key, Found)> {
    let mut out = Vec::new();
    for (k, v) in env.iter() {
        let k = k.to_string_lossy();
        let lower = k.to_ascii_lowercase();
        let Some(rest) = lower.strip_prefix(prefix) else {
            continue;
        };
        let Some(key) = KEYS.iter().find(|key| key.snake() == rest) else {
            continue;
        };
        let v = v.to_string_lossy();
        if v.is_empty() {
            continue;
        }
        out.push((
            *key,
            Found {
                val: text_value(&v),
                from: format!("the environment variable {k}"),
            },
        ));
    }
    out
}

fn text_value(v: &str) -> Val {
    match v {
        "true" => Val::Bool(true),
        "false" => Val::Bool(false),
        _ => Val::Str(v.to_string()),
    }
}

/// An `.npmrc`: `key=value` lines before any `[section]`, `#` / `;` comments, quoted
/// values unquoted, `true` / `false` booleans, `${VAR}` replaced from the environment.
fn read_ini(f: &Path, env: &Env) -> Vec<(Key, Found)> {
    let Ok(text) = std::fs::read_to_string(f) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            break;
        }
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (k, v) = match line.split_once('=') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (line, None),
        };
        let Some(key) = KEYS.iter().find(|key| key.kebab() == k) else {
            continue;
        };
        let val = match v {
            None => Val::Bool(true),
            Some(v) => {
                let unquoted = unquote_ini(v);
                if unquoted.len() == v.len() {
                    text_value(&expand_env(v, env))
                } else {
                    Val::Str(expand_env(&unquoted, env))
                }
            }
        };
        out.push((
            *key,
            Found {
                val,
                from: f.display().to_string(),
            },
        ));
    }
    out
}

fn unquote_ini(v: &str) -> String {
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        if let Ok(serde_json::Value::String(s)) = serde_json::from_str(v) {
            return s;
        }
        return v[1..v.len() - 1].to_string();
    }
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        return v[1..v.len() - 1].to_string();
    }
    v.to_string()
}

/// `${NAME}` replaced by the variable's value (left as written when it is unset).
fn expand_env(v: &str, env: &Env) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some(at) = rest.find("${") {
        let Some(end) = rest[at + 2..].find('}') else {
            break;
        };
        let name = &rest[at + 2..at + 2 + end];
        out.push_str(&rest[..at]);
        match env.get(name) {
            Some(val) => out.push_str(&val.to_string_lossy()),
            None => out.push_str(&rest[at..at + 3 + end]),
        }
        rest = &rest[at + 3 + end..];
    }
    out.push_str(rest);
    out
}

/// Top-level `key: value` lines of a YAML file. Plain scalars: `true` / `false`
/// booleans, `null` / `~` / nothing unset, `# comment` cut; `"..."` and `'...'`
/// strings. A block or flow value for one of the keys is refused rather than misread.
fn read_yaml(f: &Path, with_pre_post: bool) -> Result<Vec<(Key, Found)>, String> {
    let Ok(text) = std::fs::read_to_string(f) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t', '#', '-']) {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim().trim_matches(['"', '\'']);
        let Some(key) = KEYS.iter().find(|key| key.camel() == k) else {
            continue;
        };
        if *key == Key::PrePost && !with_pre_post {
            continue;
        }
        let v = v.trim();
        let val = if let Some(body) = v.strip_prefix('"') {
            let end = closing_double_quote(body).ok_or_else(|| unreadable(f, *key))?;
            match serde_json::from_str::<serde_json::Value>(&v[..end + 2]) {
                Ok(serde_json::Value::String(s)) => Val::Str(s),
                _ => return Err(unreadable(f, *key)),
            }
        } else if let Some(body) = v.strip_prefix('\'') {
            let mut s = String::new();
            let mut chars = body.chars().peekable();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if c == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                        s.push('\'');
                    } else {
                        closed = true;
                        break;
                    }
                } else {
                    s.push(c);
                }
            }
            if !closed {
                return Err(unreadable(f, *key));
            }
            Val::Str(s)
        } else {
            let plain = match v.find(" #") {
                Some(at) => v[..at].trim_end(),
                None => v,
            };
            if plain.starts_with(['|', '>', '[', '{', '&', '*', '!']) {
                return Err(unreadable(f, *key));
            }
            match plain {
                "" | "~" | "null" | "Null" | "NULL" => continue,
                "true" | "True" | "TRUE" => Val::Bool(true),
                "false" | "False" | "FALSE" => Val::Bool(false),
                s => Val::Str(s.to_string()),
            }
        };
        out.push((
            *key,
            Found {
                val,
                from: f.display().to_string(),
            },
        ));
    }
    Ok(out)
}

fn closing_double_quote(body: &str) -> Option<usize> {
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

fn unreadable(f: &Path, key: Key) -> String {
    format!(
        "{} sets {} in a form ghostrun does not read (use a plain or quoted single-line value, or pnpm for this package)",
        f.display(),
        key.camel()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn tmp(name: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("ghostrun-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("ws/packages/a")).unwrap();
        fs::create_dir_all(d.join("home")).unwrap();
        fs::write(
            d.join("ws/pnpm-workspace.yaml"),
            "packages:\n  - packages/*\n",
        )
        .unwrap();
        fs::write(d.join("ws/packages/a/package.json"), "{}").unwrap();
        Dir(d)
    }
    fn env_for(d: &Dir, vars: &[(&str, &str)]) -> Env {
        let mut e = Env::default();
        e.set(
            if cfg!(windows) { "USERPROFILE" } else { "HOME" },
            d.0.join("home"),
        );
        e.set("XDG_CONFIG_HOME", d.0.join("home/.config"));
        for (k, v) in vars {
            e.set(*k, *v);
        }
        e
    }
    fn pm(d: &Dir, v: Option<&str>) {
        let j = match v {
            Some(v) => format!("{{\"packageManager\": \"pnpm@{v}\"}}"),
            None => "{}".to_string(),
        };
        fs::write(d.0.join("ws/package.json"), j).unwrap();
    }
    fn res(d: &Dir, e: &Env) -> Result<Resolved, String> {
        let ws = d.0.join("ws");
        resolve(&ws.join("packages/a"), Some(&ws), e)
    }

    #[test]
    fn version_from_package_manager() {
        let d = tmp("version");
        pm(&d, Some("10.28.1+sha512.abc"));
        assert_eq!(pnpm_version(&d.0.join("ws")), Pnpm::V10);
        pm(&d, Some("9.0.0"));
        assert_eq!(pnpm_version(&d.0.join("ws")), Pnpm::V10);
        pm(&d, Some("11.29.0"));
        assert_eq!(pnpm_version(&d.0.join("ws")), Pnpm::V11);
        pm(&d, None);
        assert_eq!(pnpm_version(&d.0.join("ws")), Pnpm::V11);
    }

    #[test]
    fn unsafe_perm_is_not_a_setting() {
        let d = tmp("unsafe");
        pm(&d, Some("10.28.1"));
        fs::write(d.0.join("ws/.npmrc"), "unsafe-perm = true\n").unwrap();
        fs::write(
            d.0.join("ws/pnpm-workspace.yaml"),
            "packages:\n  - packages/*\nunsafePerm: false\n",
        )
        .unwrap();
        let r = res(&d, &env_for(&d, &[])).unwrap();
        assert_eq!(r.settings, Settings::default());
        assert!(r.notes.is_empty());
    }

    #[test]
    fn pnpm10_precedence() {
        let d = tmp("p10");
        pm(&d, Some("10.28.1"));
        fs::create_dir_all(d.0.join("home/.config/pnpm")).unwrap();
        fs::write(
            d.0.join("home/.config/pnpm/rc"),
            "node-options=--global\nscript-shell=/g\n",
        )
        .unwrap();
        fs::write(d.0.join("home/.npmrc"), "node-options=--user\n").unwrap();
        fs::write(
            d.0.join("ws/.npmrc"),
            "node-options=--root\nenable-pre-post-scripts=false\n",
        )
        .unwrap();
        let e = env_for(&d, &[]);
        let s = res(&d, &e).unwrap().settings;
        assert_eq!(s.node_options.as_deref(), Some("--root"));
        assert_eq!(s.script_shell.as_deref(), Some("/g"));
        assert!(!s.pre_post);
        fs::write(
            d.0.join("ws/packages/a/.npmrc"),
            "node-options=\"--pkg x\"\n",
        )
        .unwrap();
        assert_eq!(
            res(&d, &e).unwrap().settings.node_options.as_deref(),
            Some("--pkg x")
        );
        let e = env_for(&d, &[("NPM_CONFIG_NODE_OPTIONS", "--env")]);
        assert_eq!(
            res(&d, &e).unwrap().settings.node_options.as_deref(),
            Some("--env")
        );
        fs::write(
            d.0.join("ws/pnpm-workspace.yaml"),
            "packages:\n  - packages/*\nnodeOptions: '--yaml it''s' # c\n",
        )
        .unwrap();
        assert_eq!(
            res(&d, &e).unwrap().settings.node_options.as_deref(),
            Some("--yaml it's")
        );
        // pnpm_config_ is not pnpm 10's
        let e = env_for(&d, &[("pnpm_config_script_shell", "/p")]);
        assert_eq!(
            res(&d, &e).unwrap().settings.script_shell.as_deref(),
            Some("/g")
        );
    }

    #[test]
    fn pnpm11_ignores_npmrc_with_a_note() {
        let d = tmp("p11");
        pm(&d, None);
        fs::write(
            d.0.join("ws/.npmrc"),
            "script-shell=/bin/bash\nenable-pre-post-scripts=true\nunsafe-perm=true\n",
        )
        .unwrap();
        fs::write(d.0.join("home/.npmrc"), "node-options=--user\n").unwrap();
        let r = res(&d, &env_for(&d, &[])).unwrap();
        assert_eq!(r.settings, Settings::default());
        assert_eq!(r.notes.len(), 1, "{:?}", r.notes);
        assert!(r.notes[0].contains("script-shell"));
        // npm_config_ is not pnpm 11's
        let r = res(&d, &env_for(&d, &[("npm_config_node_options", "--x")])).unwrap();
        assert_eq!(r.settings.node_options, None);
    }

    #[test]
    fn pnpm11_precedence() {
        let d = tmp("p11prec");
        pm(&d, Some("11.29.0"));
        fs::create_dir_all(d.0.join("home/.config/pnpm")).unwrap();
        fs::write(
            d.0.join("home/.config/pnpm/config.yaml"),
            "nodeOptions: --global\nscriptShell: \"/g\"\nenablePrePostScripts: false\n",
        )
        .unwrap();
        fs::write(
            d.0.join("ws/pnpm-workspace.yaml"),
            "packages:\n  - packages/*\nnodeOptions: --yaml\n",
        )
        .unwrap();
        let s = res(&d, &env_for(&d, &[])).unwrap().settings;
        assert_eq!(s.node_options.as_deref(), Some("--yaml"));
        assert_eq!(s.script_shell.as_deref(), Some("/g"));
        assert!(
            s.pre_post,
            "enablePrePostScripts is not read from the global config.yaml"
        );
        let e = env_for(
            &d,
            &[
                ("PNPM_CONFIG_NODE_OPTIONS", "--env"),
                ("pnpm_config_enable_pre_post_scripts", "false"),
            ],
        );
        let s = res(&d, &e).unwrap().settings;
        assert_eq!(s.node_options.as_deref(), Some("--env"));
        assert!(!s.pre_post);
    }

    #[test]
    fn shell_emulator() {
        let d = tmp("emu");
        pm(&d, None);
        let yaml = |extra: &str| {
            fs::write(
                d.0.join("ws/pnpm-workspace.yaml"),
                format!("packages:\n  - packages/*\n{extra}"),
            )
            .unwrap()
        };
        let e = env_for(&d, &[]);
        yaml("shellEmulator: true\n");
        assert!(res(&d, &e).unwrap_err().contains("shell-emulator"));
        yaml("shellEmulator: false\n");
        assert!(res(&d, &e).is_ok());
        // pnpm: shellEmulator === true; a string is not
        yaml("shellEmulator: \"true\"\n");
        assert!(res(&d, &e).is_ok());
        // ignored by pnpm when scriptShell is set
        yaml("shellEmulator: true\nscriptShell: bash\n");
        assert_eq!(
            res(&d, &e).unwrap().settings.script_shell.as_deref(),
            Some("bash")
        );
        yaml("shellEmulator: |\n  x\n");
        assert!(res(&d, &e).unwrap_err().contains("form"));
    }

    #[test]
    fn yaml_values() {
        let d = tmp("yaml");
        pm(&d, None);
        let e = env_for(&d, &[]);
        let yaml = |extra: &str| {
            fs::write(
                d.0.join("ws/pnpm-workspace.yaml"),
                format!("packages:\n  - packages/*\n{extra}"),
            )
            .unwrap()
        };
        // a quoted "false" is a string, which pnpm treats as true
        yaml("enablePrePostScripts: \"false\"\n");
        assert!(res(&d, &e).unwrap().settings.pre_post);
        yaml("enablePrePostScripts: false # off\n");
        assert!(!res(&d, &e).unwrap().settings.pre_post);
        yaml("nodeOptions: \"--a \\\"b\\\"\"\n");
        assert_eq!(
            res(&d, &e).unwrap().settings.node_options.as_deref(),
            Some("--a \"b\"")
        );
        yaml("nodeOptions: ~\n");
        assert_eq!(res(&d, &e).unwrap().settings.node_options, None);
    }

    #[test]
    fn ini_env_expansion() {
        let d = tmp("ini");
        pm(&d, Some("10.0.0"));
        fs::write(
            d.0.join("ws/.npmrc"),
            "node-options=${BASE} --x ${UNSET}\n[section]\nscript-shell=/s\n",
        )
        .unwrap();
        let s = res(&d, &env_for(&d, &[("BASE", "--b")])).unwrap().settings;
        assert_eq!(s.node_options.as_deref(), Some("--b --x ${UNSET}"));
        assert_eq!(s.script_shell, None);
    }
}
