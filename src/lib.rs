//! ghostrun: run a `package.json` script the way `pnpm run` does, then become the
//! command. See spec/ghostrun.md.

pub mod env;
mod exec;
pub mod manifest;
pub mod plan;
pub mod quote;
pub mod settings;
pub mod shell;

use std::path::PathBuf;

const USAGE: &str = "\
Usage: grun [-C <dir> | --dir <dir> | --filter <path>] <script | binary> [args...]
       grun [-C <dir>]        list the package's scripts
       grun --help | --version

Runs a package.json script the way `pnpm run` does (PATH, npm_* variables,
pre/post scripts, `sh -c`), then replaces itself with the command: no package
manager process stays alive. Everything after the script name, `--` included,
is passed to the script. With no script of that name, runs the binary of that
name in node_modules/.bin (the package's, then the workspace root's), as
`pnpm <name>` does. `ghostrun` is the same command.

  -C, --dir <dir>     the package in <dir> instead of the current directory
  --filter <path>     the same, pnpm's spelling (a path: ./x, ../x)
  -h, --help          this help
  -V, --version       the version
";

struct Cli {
    dir: Option<String>,
    script: Option<String>,
    args: Vec<String>,
}

enum Parsed {
    Run(Cli),
    Help,
    Version,
}

fn parse(argv: Vec<String>) -> Result<Parsed, String> {
    let mut dir = None;
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        let (opt, inline) = match a.split_once('=') {
            Some((o, v)) if o.starts_with("--") => (o.to_string(), Some(v.to_string())),
            _ => (a.clone(), None),
        };
        match opt.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            "-C" | "--dir" | "--filter" => {
                if dir.is_some() {
                    return Err("only one of -C, --dir, --filter, once".into());
                }
                let v = match inline {
                    Some(v) => v,
                    None => it
                        .next()
                        .ok_or_else(|| format!("{opt} needs a directory"))?,
                };
                if v.is_empty() {
                    return Err(format!("{opt} needs a directory"));
                }
                if opt == "--filter" && !is_path_selector(&v) {
                    return Err(format!(
                        "--filter {v}: only a path selector is supported (./dir or ../dir); use pnpm for name or dependency selectors"
                    ));
                }
                dir = Some(v);
            }
            o if o.starts_with('-') && o.len() > 1 => return Err(format!("unknown option {o}")),
            _ => {
                return Ok(Parsed::Run(Cli {
                    dir,
                    script: Some(a),
                    args: it.collect(),
                }));
            }
        }
    }
    Ok(Parsed::Run(Cli {
        dir,
        script: None,
        args: Vec::new(),
    }))
}

/// The whole command line; `name` is the command's name for messages.
pub fn main(name: &str) -> ! {
    let argv: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect()
    {
        Ok(v) => v,
        Err(_) => fail(name, 2, "arguments must be valid UTF-8"),
    };
    let cli = match parse(argv) {
        Ok(Parsed::Help) => {
            print!("{USAGE}");
            std::process::exit(0)
        }
        Ok(Parsed::Version) => {
            println!("ghostrun {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0)
        }
        Ok(Parsed::Run(cli)) => cli,
        Err(e) => fail(name, 2, &format!("{e}\n\n{USAGE}")),
    };

    let cwd = match std::env::current_dir() {
        Ok(d) => d,
        Err(e) => fail(name, 1, &format!("no current directory: {e}")),
    };
    let pkg_dir: PathBuf = match &cli.dir {
        Some(d) => plan::normalize(&cwd.join(d)),
        None => cwd.clone(),
    };

    let Some(script) = cli.script else {
        match manifest::Manifest::load(&pkg_dir) {
            Ok(m) => {
                for (k, v) in m.scripts() {
                    println!("  {k}\n    {v}");
                }
                std::process::exit(0)
            }
            Err(e) => fail(name, 1, &e),
        }
    };

    let stages = match plan::plan(
        &pkg_dir,
        &script,
        &cli.args,
        &cwd,
        &env::Env::from_process(),
    ) {
        Ok(p) => {
            for n in &p.notes {
                eprintln!("{name}: {n}");
            }
            p.stages
        }
        Err(plan::PlanError::NotFound(e)) => fail(name, 1, &e),
        Err(plan::PlanError::Refused(e)) => fail(name, 2, &e),
    };
    match exec::run(stages) {
        Ok(code) => std::process::exit(code),
        Err(e) => fail(name, 127, &e),
    }
}

/// A `--filter` value naming exactly one directory: `.`, `..`, `./x`, `../x`, without
/// pnpm's dependency (`...`), glob or other selector syntax. (pnpm 10 and 11 select
/// exactly the project in that directory, not the projects under it: measured.)
pub fn is_path_selector(v: &str) -> bool {
    (v == "." || v == ".." || v.starts_with("./") || v.starts_with("../"))
        && !v.contains("...")
        && !v.contains(['*', '?', '[', ']', '{', '}', '^', '!'])
}

fn fail(name: &str, code: i32, msg: &str) -> ! {
    eprintln!("{name}: {msg}");
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    use super::is_path_selector;

    #[test]
    fn path_selectors() {
        for ok in [".", "..", "./a", "../a/b", "./a/"] {
            assert!(is_path_selector(ok), "{ok}");
        }
        for bad in [
            "a",
            "@x/a",
            "./a...",
            "...^./a",
            "./packages/*",
            "{./a}",
            "!./a",
            "./a[1]",
        ] {
            assert!(!is_path_selector(bad), "{bad}");
        }
    }
}
