//! From a package and a script name to the stages to run (spec 3.2 to 3.4).

use crate::env::{Env, bin_dirs, find_bin, prepend_path, strip_inherited, which};
use crate::manifest::Manifest;
use crate::quote::append_args;
use crate::settings;
use std::path::{Path, PathBuf};

/// What a stage runs, in `dir` with `env`.
#[derive(Debug)]
pub struct Stage {
    pub dir: PathBuf,
    pub env: Env,
    pub run: Run,
}

#[derive(Debug)]
pub enum Run {
    /// `sh -c <line>` (Windows: `%ComSpec% /d /s /c <line>`), or `<shell> -c <line>`
    /// with the `script-shell` setting (D12)
    Shell { line: String, shell: Option<String> },
    /// a binary of `node_modules/.bin` (D10), executed directly with these arguments
    Bin {
        path: PathBuf,
        name: String,
        args: Vec<String>,
    },
}

impl Stage {
    /// For messages: the line, or the binary and its arguments.
    pub fn describe(&self) -> String {
        match &self.run {
            Run::Shell { line, .. } => line.clone(),
            Run::Bin { path, args, .. } => append_args(&path.to_string_lossy(), args),
        }
    }
}

pub enum PlanError {
    /// status 1 (pnpm's)
    NotFound(String),
    /// status 2 (refused setting)
    Refused(String),
}

/// The nearest directory at or above `dir` holding `pnpm-workspace.yaml`.
pub fn workspace_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| d.join("pnpm-workspace.yaml").is_file())
        .map(Path::to_path_buf)
}

/// The stages to run, and notes for the user about settings (D12).
pub struct Plan {
    pub stages: Vec<Stage>,
    pub notes: Vec<String>,
}

pub fn plan(
    pkg_dir: &Path,
    name: &str,
    args: &[String],
    init_cwd: &Path,
    inherited: &Env,
) -> Result<Plan, PlanError> {
    let manifest = Manifest::load(pkg_dir).map_err(PlanError::NotFound)?;
    let root = workspace_root(pkg_dir);
    let resolved =
        settings::resolve(pkg_dir, root.as_deref(), inherited).map_err(PlanError::Refused)?;
    let notes = resolved.notes;
    let settings = resolved.settings;

    let ctx = Ctx {
        pkg_dir,
        root: root.as_deref(),
        manifest: &manifest,
        init_cwd,
        inherited,
        settings: &settings,
    };
    let main = match manifest.script(name) {
        Some(s) => s.to_string(),
        None if name == "start" && pkg_dir.join("server.js").is_file() => {
            "node server.js".to_string()
        }
        None => {
            // D10: the binary of that name, without pre/post stages or lifecycle variables
            if let Some(path) = find_bin(name, &bin_dirs(pkg_dir, ctx.root)) {
                return Ok(Plan {
                    stages: vec![Stage {
                        dir: pkg_dir.to_path_buf(),
                        env: ctx.with_exec_name(ctx.base_env()),
                        run: Run::Bin {
                            path,
                            name: name.to_string(),
                            args: args.to_vec(),
                        },
                    }],
                    notes,
                });
            }
            let names: Vec<&str> = manifest.scripts().iter().map(|(k, _)| *k).collect();
            return Err(PlanError::NotFound(format!(
                "no script or binary \"{name}\" in {}{}",
                manifest.path.display(),
                if names.is_empty() {
                    String::new()
                } else {
                    format!("; its scripts: {}", names.join(", "))
                }
            )));
        }
    };
    let mut stages = Vec::new();
    let pre = format!("pre{name}");
    let post = format!("post{name}");
    if let Some(line) = manifest.script(&pre)
        && settings.pre_post
        && !main.contains(&pre)
    {
        stages.extend(ctx.stage(&pre, line));
    }

    stages.extend(ctx.stage(name, &append_args(&main, args)));

    if let Some(line) = manifest.script(&post)
        && settings.pre_post
        && !main.contains(&post)
    {
        stages.extend(ctx.stage(&post, line));
    }
    Ok(Plan { stages, notes })
}

struct Ctx<'a> {
    pkg_dir: &'a Path,
    root: Option<&'a Path>,
    manifest: &'a Manifest,
    init_cwd: &'a Path,
    inherited: &'a Env,
    settings: &'a settings::Settings,
}

impl Ctx<'_> {
    /// A stage, or nothing for pnpm's special case `npx only-allow pnpm`.
    fn stage(&self, event: &str, line: &str) -> Option<Stage> {
        if line == "npx only-allow pnpm" {
            return None;
        }
        Some(Stage {
            dir: self.pkg_dir.to_path_buf(),
            env: self.env(event, line),
            run: Run::Shell {
                line: line.to_string(),
                shell: self.settings.script_shell.clone(),
            },
        })
    }

    fn env(&self, event: &str, line: &str) -> Env {
        let mut env = self.base_env();
        env.set("npm_lifecycle_event", event);
        env.set("npm_lifecycle_script", line);
        env
    }

    /// pnpm's exec sets `PNPM_PACKAGE_NAME` (its `pnpm run` does not).
    fn with_exec_name(&self, mut env: Env) -> Env {
        if let Some(n) = self.manifest.json.get("name").and_then(|v| v.as_str()) {
            env.set("PNPM_PACKAGE_NAME", n);
        }
        env
    }

    /// The script environment without `npm_lifecycle_*` (D10.3: a binary gets this).
    fn base_env(&self) -> Env {
        let mut env = self.inherited.clone();
        strip_inherited(&mut env);
        for (k, v) in self.manifest.package_env() {
            env.set(k, v);
        }
        env.set("npm_package_json", self.manifest.path.as_os_str());
        env.set("INIT_CWD", self.init_cwd.as_os_str());
        env.set("PNPM_SCRIPT_SRC_DIR", self.pkg_dir.as_os_str());
        env.set("pnpm_config_verify_deps_before_run", "false");
        env.set("npm_command", "run-script");
        prepend_path(&mut env, &bin_dirs(self.pkg_dir, self.root));
        // NODE: inherited, else the `node` this PATH finds (pnpm: the Node running it)
        let node = match env.get("NODE") {
            Some(n) if !n.is_empty() => Some(n.to_os_string()),
            _ => which("node", env.path()).map(|p| p.into_os_string()),
        };
        if let Some(node) = node {
            env.set("NODE", node.clone());
            env.set("npm_node_execpath", node);
        }
        // `node-options` (D12): replaces an inherited NODE_OPTIONS, for scripts and
        // binaries alike (measured: pnpm run and pnpm's exec)
        if let Some(o) = &self.settings.node_options {
            env.set("NODE_OPTIONS", o);
        }
        env
    }
}

/// `a/./b/../c` -> `a/c`, lexically (as Node's path.resolve does).
pub fn normalize(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
