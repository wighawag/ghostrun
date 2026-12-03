//! Making the shell replace itself with the line's last command.
//!
//! bash and upstream dash exec the last simple command of `sh -c` on their own, but
//! not every `sh` does: Debian's and Ubuntu's dash keep running as the command's
//! parent (measured on GitHub's ubuntu runner). So when the line is a simple command,
//! or a chain of simple commands joined by `&&`, ghostrun writes the `exec` itself:
//! `a && b` becomes `a && exec b`, which means the same to every POSIX shell (`b`
//! only runs when everything before it succeeded, and its status is the line's).
//! Anything else is left as it is.

/// Words that make a command something other than "run this program".
const NOT_A_PROGRAM: &[&str] = &[
    // reserved words
    "!", "{", "}", "case", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if",
    "in", "select", "then", "time", "until", "while", "[[",
    "]]", // builtins, which `exec` would replace by a program or fail on
    ".", ":", "[", "alias", "bg", "break", "builtin", "cd", "command", "continue", "echo", "eval",
    "exec", "exit", "export", "false", "fg", "getopts", "hash", "jobs", "kill", "let", "local",
    "printf", "pwd", "read", "readonly", "return", "set", "shift", "source", "test", "times",
    "trap", "true", "type", "typeset", "ulimit", "umask", "unalias", "unset", "wait",
];

/// The line with `exec ` before its last command when that is safe, else unchanged.
pub fn exec_last_command(line: &str) -> String {
    match last_segment_start(line) {
        Some(at) => format!("{}exec {}", &line[..at], &line[at..]),
        None => line.to_string(),
    }
}

/// Where the last `&&`-separated segment's first word starts, when the whole line is
/// simple commands joined by `&&` and that word names a program.
fn last_segment_start(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut segment_start = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'\'' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'\'' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return None; // unterminated
                }
                i += 1;
            }
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    match bytes[i] {
                        b'\\' => i += 2,
                        b'`' => return None,
                        b'$' if bytes.get(i + 1) == Some(&b'(') => return None,
                        _ => i += 1,
                    }
                }
                if i >= bytes.len() {
                    return None;
                }
                i += 1;
            }
            b'&' if bytes.get(i + 1) == Some(&b'&') => {
                // an earlier segment must at least start with a plain word
                first_word(&line[segment_start..i])?;
                i += 2;
                segment_start = i;
            }
            b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')' | b'`' | b'\n' | b'\r' => return None,
            b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => return None,
            _ => i += 1,
        }
    }
    let last = &line[segment_start..];
    if !names_a_program(last) {
        return None;
    }
    let lead = last.len() - last.trim_start().len();
    Some(segment_start + lead)
}

/// The first word of a segment, when it is a plain unquoted word.
fn first_word(segment: &str) -> Option<&str> {
    let w = segment.split_whitespace().next()?;
    if w.contains(['\'', '"', '\\', '$', '{', '}', '*', '?', '[']) {
        return None;
    }
    Some(w)
}

fn names_a_program(segment: &str) -> bool {
    match first_word(segment) {
        Some(w) => !NOT_A_PROGRAM.contains(&w) && !is_assignment(w),
        None => false,
    }
}

fn is_assignment(w: &str) -> bool {
    match w.split_once('=') {
        Some((name, _)) => {
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixed() {
        for (line, want) in [
            ("node x.js", "exec node x.js"),
            (
                "  node x.js 'a b' \"c d\"",
                "  exec node x.js 'a b' \"c d\"",
            ),
            ("true && node x", "true && exec node x"),
            (
                "wait-on ./generated && ldenv -m localhost pnpm as-soon -w g @@MODE @@",
                "wait-on ./generated && exec ldenv -m localhost pnpm as-soon -w g @@MODE @@",
            ),
            ("cd web && vite dev", "cd web && exec vite dev"),
            (
                "echo $HOME && node x $npm_package_name",
                "echo $HOME && exec node x $npm_package_name",
            ),
            (
                "node -e \"console.log(1)\"",
                "exec node -e \"console.log(1)\"",
            ),
            (
                "hardhat --network local node --port 'a&&b'",
                "exec hardhat --network local node --port 'a&&b'",
            ),
        ] {
            assert_eq!(exec_last_command(line), want, "{line}");
        }
    }

    #[test]
    fn left_alone() {
        for line in [
            "node x || true",
            "a; b",
            "a | b",
            "a & b",
            "a > out",
            "(cd x && y)",
            "echo hi",
            "kill -9 $$",
            "exit 3",
            "FOO=1 node x",
            "a && FOO=1 node x",
            "a && exit 3",
            "if true; then x; fi",
            "node x # c",
            "node \"$(pwd)\"",
            "node `pwd`",
            "\"node\" x",
            "$CMD x",
            "a\nb",
            "node 'unterminated",
            "",
            "exec node x",
        ] {
            assert_eq!(exec_last_command(line), line, "{line:?}");
        }
    }
}
