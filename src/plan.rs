//! From a package and a script name to the stages to run (spec 3.2 to 3.4).

use crate::elide;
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
    /// `sh -c <line>` (Windows: `%ComSpec% /d /s /c <line>`)
    Shell(String),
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
            Run::Shell(line) => line.clone(),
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

const MAX_DEPTH: usize = 16;

/// The nearest directory at or above `dir` holding `pnpm-workspace.yaml`.
pub fn workspace_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| d.join("pnpm-workspace.yaml").is_file())
        .map(Path::to_path_buf)
}

pub fn plan(
    pkg_dir: &Path,
    script: &str,
    args: &[String],
    init_cwd: &Path,
    inherited: &Env,
) -> Result<Vec<Stage>, PlanError> {
    plan_at(pkg_dir, script, args, init_cwd, inherited, 0)
}

fn plan_at(
    pkg_dir: &Path,
    name: &str,
    args: &[String],
    init_cwd: &Path,
    inherited: &Env,
    depth: usize,
) -> Result<Vec<Stage>, PlanError> {
    if depth > MAX_DEPTH {
        return Err(PlanError::NotFound(format!(
            "scripts nest deeper than {MAX_DEPTH} levels (a script calling itself?), at \"{name}\" in {}",
            pkg_dir.display()
        )));
    }
    let manifest = Manifest::load(pkg_dir).map_err(PlanError::NotFound)?;
    let root = workspace_root(pkg_dir);
    settings::check(pkg_dir, root.as_deref()).map_err(PlanError::Refused)?;

    let ctx = Ctx {
        pkg_dir,
        root: root.as_deref(),
        manifest: &manifest,
        init_cwd,
        inherited,
    };
    let main = match manifest.script(name) {
        Some(s) => s.to_string(),
        None if name == "start" && pkg_dir.join("server.js").is_file() => {
            "node server.js".to_string()
        }
        None => {
            // D10: the binary of that name, without pre/post stages or lifecycle variables
            if let Some(path) = find_bin(name, &bin_dirs(pkg_dir, ctx.root)) {
                return Ok(vec![Stage {
                    dir: pkg_dir.to_path_buf(),
                    env: ctx.with_exec_name(ctx.base_env()),
                    run: Run::Bin {
                        path,
                        name: name.to_string(),
                        args: args.to_vec(),
                    },
                }]);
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
        && !main.contains(&pre)
    {
        stages.extend(ctx.stage(&pre, line));
    }

    match nested(&ctx, &main) {
        Some(Nested::Bin(path, bin, fixed)) => {
            // D10.9: the binary in the outer stage's environment, as pnpm's exec leaves it
            let env = ctx.with_exec_name(ctx.env(name, &append_args(&main, args)));
            let mut all_args = fixed;
            all_args.extend_from_slice(args);
            stages.push(Stage {
                dir: pkg_dir.to_path_buf(),
                env,
                run: Run::Bin {
                    path,
                    name: bin,
                    args: all_args,
                },
            });
        }
        Some(Nested::Script(dir, script, nested_args)) => {
            // the inner pnpm's own stages, on top of the environment the outer stage would have
            let outer = ctx.env(name, &append_args(&main, args));
            let mut all_args = nested_args;
            all_args.extend_from_slice(args);
            stages.extend(plan_at(
                &dir,
                &script,
                &all_args,
                pkg_dir,
                &outer,
                depth + 1,
            )?);
        }
        None => stages.extend(ctx.stage(name, &append_args(&main, args))),
    }

    if let Some(line) = manifest.script(&post)
        && !main.contains(&post)
    {
        stages.extend(ctx.stage(&post, line));
    }
    Ok(stages)
}

struct Ctx<'a> {
    pkg_dir: &'a Path,
    root: Option<&'a Path>,
    manifest: &'a Manifest,
    init_cwd: &'a Path,
    inherited: &'a Env,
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
            run: Run::Shell(line.to_string()),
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
        env
    }
}

enum Nested {
    /// D7: (directory, script, fixed arguments)
    Script(PathBuf, String, Vec<String>),
    /// D10.9: (binary, name, fixed arguments), in the same package
    Bin(PathBuf, String, Vec<String>),
}

/// D7 and D10.9: the main line as a nested pnpm call ghostrun can resolve itself.
fn nested(ctx: &Ctx, main: &str) -> Option<Nested> {
    let n = elide::parse(main)?;
    // `pnpm <name>`, no script of that name: pnpm's exec of the binary (only without a
    // selector, which pnpm's implicit exec mishandles or handles differently by version)
    if n.dir.is_none() && !n.run && ctx.manifest.script(&n.script).is_none() {
        let path = find_bin(&n.script, &bin_dirs(ctx.pkg_dir, ctx.root))?;
        return Some(Nested::Bin(path, n.script, n.fixed));
    }
    // where `--filter ./x` points differs between pnpm versions outside the workspace root
    if n.filter && ctx.root != Some(ctx.pkg_dir) {
        return None;
    }
    let dir = match &n.dir {
        Some(d) => normalize(&ctx.pkg_dir.join(d)),
        None => ctx.pkg_dir.to_path_buf(),
    };
    let target = Manifest::load(&dir).ok()?;
    target.script(&n.script)?;
    Some(Nested::Script(dir, n.script, n.fixed))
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
