//! D8: settings that would make pnpm run a script differently are refused, naming
//! the setting and the file, instead of being silently ignored.

use std::path::Path;

const NPMRC_KEYS: [&str; 5] = [
    "script-shell",
    "shell-emulator",
    "enable-pre-post-scripts",
    "node-options",
    "unsafe-perm",
];
const YAML_KEYS: [&str; 5] = [
    "scriptShell",
    "shellEmulator",
    "enablePrePostScripts",
    "nodeOptions",
    "unsafePerm",
];

/// Checks the package's `.npmrc`, and the workspace root's `.npmrc` and `pnpm-workspace.yaml`.
pub fn check(pkg_dir: &Path, workspace_root: Option<&Path>) -> Result<(), String> {
    let mut npmrcs = vec![pkg_dir.join(".npmrc")];
    if let Some(root) = workspace_root
        && root != pkg_dir
    {
        npmrcs.push(root.join(".npmrc"));
    }
    for f in npmrcs {
        if let Ok(text) = std::fs::read_to_string(&f) {
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                let key = line.split('=').next().unwrap_or("").trim();
                if NPMRC_KEYS.contains(&key) {
                    return Err(refusal(key, &f));
                }
            }
        }
    }
    if let Some(root) = workspace_root {
        let f = root.join("pnpm-workspace.yaml");
        if let Ok(text) = std::fs::read_to_string(&f) {
            for line in text.lines() {
                // a top-level key: no indentation
                if line.starts_with([' ', '\t', '#', '-']) {
                    continue;
                }
                let key = line
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['"', '\'']);
                if YAML_KEYS.contains(&key) {
                    return Err(refusal(key, &f));
                }
            }
        }
    }
    Ok(())
}

fn refusal(key: &str, file: &Path) -> String {
    format!(
        "{} sets {key}, which changes how pnpm runs scripts; ghostrun does not implement it (use pnpm for this package)",
        file.display()
    )
}
