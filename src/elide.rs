//! D7: a script line that is only a nested `pnpm` call of another script, resolved
//! by ghostrun itself instead of starting pnpm.

use crate::quote::is_safe;

#[derive(Debug, PartialEq, Eq)]
pub struct Nested {
    /// the target directory, relative to the package running the line (None: the same package)
    pub dir: Option<String>,
    pub script: String,
    /// tokens after the script name, passed before ghostrun's own arguments
    pub fixed: Vec<String>,
    /// the directory came from `--filter` / `-F` (relative to the cwd in pnpm 10 and
    /// up to 11.25, to the workspace root in 11.29), not `-C` / `--dir`
    pub filter: bool,
    /// the line says `run` (then a name that is not a script is pnpm's error, not a
    /// binary: D10.9)
    pub run: bool,
}

/// pnpm 11.25.0's command names and aliases (and pnpm 10's `server`, `stop`, the
/// `test` / `start` shortcuts, `help`): without `run`, such a name is a pnpm command,
/// not a script, so the line is left to pnpm.
const PNPM_COMMANDS: &[&str] = &[
    "access",
    "add",
    "adduser",
    "approve-builds",
    "audit",
    "bin",
    "bugs",
    "c",
    "cache",
    "cat-file",
    "cat-index",
    "change",
    "ci",
    "clean",
    "clean-install",
    "completion",
    "config",
    "create",
    "dedupe",
    "deploy",
    "deprecate",
    "dislink",
    "dist-tag",
    "dist-tags",
    "dlx",
    "docs",
    "doctor",
    "env",
    "exec",
    "fetch",
    "find",
    "find-hash",
    "get",
    "help",
    "home",
    "i",
    "ic",
    "ignored-builds",
    "import",
    "info",
    "init",
    "install",
    "install-clean",
    "install-test",
    "issues",
    "it",
    "la",
    "lane",
    "licenses",
    "link",
    "list",
    "ll",
    "ln",
    "login",
    "logout",
    "ls",
    "m",
    "multi",
    "outdated",
    "owner",
    "owners",
    "pack",
    "pack-app",
    "patch",
    "patch-commit",
    "patch-remove",
    "peers",
    "ping",
    "pkg",
    "prefix",
    "prune",
    "publish",
    "purge",
    "rb",
    "rebuild",
    "recursive",
    "remove",
    "repo",
    "restart",
    "rm",
    "root",
    "rt",
    "run",
    "run-script",
    "runtime",
    "s",
    "sbom",
    "se",
    "search",
    "self-update",
    "server",
    "set",
    "set-script",
    "setup",
    "show",
    "ss",
    "stage",
    "star",
    "stars",
    "start",
    "stop",
    "store",
    "t",
    "team",
    "test",
    "tst",
    "un",
    "undeprecate",
    "uni",
    "uninstall",
    "unlink",
    "unpublish",
    "unstar",
    "up",
    "update",
    "upgrade",
    "v",
    "version",
    "view",
    "whoami",
    "why",
    "with",
    "x",
];

/// `pnpm [run] [(--filter|-F) <./path> | (-C|--dir) <path>] [run] <script> [plain tokens]`
pub fn parse(line: &str) -> Option<Nested> {
    // a newline (or another separator than space and tab) means several commands to sh
    if line.contains(|c: char| c.is_whitespace() && c != ' ' && c != '\t') {
        return None;
    }
    let tokens: Vec<&str> = line.split([' ', '\t']).filter(|t| !t.is_empty()).collect();
    if tokens.first() != Some(&"pnpm") || !tokens.iter().all(|t| is_safe(t)) {
        return None;
    }
    let mut dir: Option<String> = None;
    let mut filter = false;
    let mut explicit_run = false;
    let mut i = 1;
    while i < tokens.len() {
        let t = tokens[i];
        let (opt, inline) = match t.split_once('=') {
            Some((o, v)) if o.starts_with("--") => (o, Some(v)),
            _ => (t, None),
        };
        match opt {
            "run" | "run-script" if !explicit_run => {
                explicit_run = true;
                i += 1;
            }
            "--filter" | "-F" | "-C" | "--dir" if dir.is_none() => {
                let value = match inline {
                    Some(v) => v,
                    None => {
                        i += 1;
                        *tokens.get(i)?
                    }
                };
                if value.is_empty() || value.starts_with('-') {
                    return None;
                }
                if matches!(opt, "--filter" | "-F") && !is_path_selector(value) {
                    return None;
                }
                dir = Some(value.to_string());
                filter = matches!(opt, "--filter" | "-F");
                i += 1;
            }
            _ if t.starts_with('-') => return None,
            _ => {
                if !explicit_run && PNPM_COMMANDS.contains(&t) {
                    return None;
                }
                return Some(Nested {
                    dir,
                    script: t.to_string(),
                    fixed: tokens[i + 1..].iter().map(|s| s.to_string()).collect(),
                    filter,
                    run: explicit_run,
                });
            }
        }
    }
    None
}

/// A `--filter` value naming exactly one directory: `.`, `..`, `./x`, `../x`, without
/// pnpm's dependency (`...`), glob or other selector syntax. (pnpm 10 and 11 select
/// exactly the project in that directory, not the projects under it: measured.)
pub fn is_path_selector(v: &str) -> bool {
    (v == "." || v == ".." || v.starts_with("./") || v.starts_with("../"))
        && !v.contains("...")
        && !v.contains(['*', '?', '[', ']', '{', '}', '^', '!'])
}

#[cfg(test)]
mod tests {
    use super::*;

    type Shape = Option<(Option<String>, String, Vec<String>, bool)>;

    /// expected: the directory, the script, the fixed tokens, and whether the line says `run`
    /// (not kept, documents the form)
    fn n(dir: Option<&str>, script: &str, fixed: &[&str], _explicit_run: bool) -> Shape {
        let filter = false;
        Some((
            dir.map(String::from),
            script.into(),
            fixed.iter().map(|s| s.to_string()).collect(),
            filter,
        ))
    }

    /// what parse() gives, the filter flag ignored (checked in `filter_flag`)
    fn parse(line: &str) -> Shape {
        super::parse(line).map(|n| (n.dir, n.script, n.fixed, false))
    }

    #[test]
    fn filter_flag() {
        assert!(super::parse("pnpm --filter ./a dev").unwrap().filter);
        assert!(super::parse("pnpm -F ./a dev").unwrap().filter);
        assert!(!super::parse("pnpm -C a dev").unwrap().filter);
        assert!(!super::parse("pnpm --dir=a dev").unwrap().filter);
    }

    #[test]
    fn run_flag() {
        assert!(super::parse("pnpm run dev").unwrap().run);
        assert!(super::parse("pnpm --filter ./a run dev").unwrap().run);
        assert!(!super::parse("pnpm hardhat node").unwrap().run);
        assert!(!super::parse("pnpm -C a dev").unwrap().run);
    }

    #[test]
    fn recognised() {
        assert_eq!(
            parse("pnpm --filter ./contracts node:local"),
            n(Some("./contracts"), "node:local", &[], false)
        );
        assert_eq!(
            parse("pnpm run --filter ./contracts deploy"),
            n(Some("./contracts"), "deploy", &[], true)
        );
        assert_eq!(
            parse("pnpm --filter ./web run dev"),
            n(Some("./web"), "dev", &[], true)
        );
        assert_eq!(
            parse("pnpm -C packages/a dump x y"),
            n(Some("packages/a"), "dump", &["x", "y"], false)
        );
        assert_eq!(
            parse("pnpm --dir=packages/a dump"),
            n(Some("packages/a"), "dump", &[], false)
        );
        assert_eq!(parse("pnpm -F ../x a"), n(Some("../x"), "a", &[], false));
        assert_eq!(
            parse("pnpm contracts:test"),
            n(None, "contracts:test", &[], false)
        );
        assert_eq!(
            parse("  pnpm   run   test  --x "),
            n(None, "test", &["--x"], true)
        );
        assert_eq!(
            parse("pnpm\t--filter ./a\tdev"),
            n(Some("./a"), "dev", &[], false)
        );
    }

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

    #[test]
    fn left_to_pnpm() {
        for line in [
            "pnpm --filter ./web dev && echo",
            "pnpm --filter web dev",
            "pnpm --filter ./web... dev",
            "pnpm --filter ./a --filter ./b dev",
            "pnpm --silent --filter ./a dev",
            "pnpm -r dev",
            "pnpm test",
            "pnpm install",
            "pnpm exec x",
            "pnpm --filter ./a 'dev'",
            "pnpm run",
            "pnpm",
            "npm run dev",
            "ldenv pnpm dev",
            "pnpm -C",
            "pnpm a\npnpm b",
            "pnpm --filter ./a\rdev",
        ] {
            assert_eq!(parse(line), None, "{line}");
        }
    }
}
