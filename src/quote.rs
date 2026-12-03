//! Appending arguments to a script line, as pnpm does (spec 2.2).

/// A token that needs no quoting for `sh`: shlex 3's safe set, `[A-Za-z0-9_@%+=:,./-]`.
pub fn is_safe(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'_' | b'@' | b'%' | b'+' | b'=' | b':' | b',' | b'.' | b'/' | b'-'
                )
        })
}

/// shlex 3.0.0's `quote`, which pnpm uses on Unix.
pub fn quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    if is_safe(s) {
        return s.to_string();
    }
    // "'" + s.replace(/('+)/g, `'"$1"'`) + "'", then a leading or trailing '' removed
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            let mut run = String::from("'");
            while chars.peek() == Some(&'\'') {
                run.push(chars.next().unwrap());
            }
            out.push_str("'\"");
            out.push_str(&run);
            out.push_str("\"'");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    let mut out = out.as_str();
    if let Some(rest) = out.strip_prefix("''") {
        out = rest;
    }
    if let Some(rest) = out.strip_suffix("''") {
        out = rest;
    }
    out.to_string()
}

/// `JSON.stringify(arg)`, which pnpm uses on Windows.
pub fn quote_windows(s: &str) -> String {
    serde_json::to_string(s).expect("a string serialises")
}

/// The script line with the arguments appended (pnpm: only when there are arguments).
pub fn append_args(line: &str, args: &[String]) -> String {
    if args.is_empty() {
        return line.to_string();
    }
    let q: Vec<String> = args
        .iter()
        .map(|a| {
            if cfg!(windows) {
                quote_windows(a)
            } else {
                quote(a)
            }
        })
        .collect();
    format!("{line} {}", q.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_like_shlex() {
        // measured from pnpm 10.28.1 and 11.25.0 (spec 2.2)
        let cases = [
            ("a b", "'a b'"),
            ("$HOME", "'$HOME'"),
            ("it's", "'it'\"'\"'s'"),
            ("", "''"),
            ("*", "'*'"),
            ("a\"b", "'a\"b'"),
            ("--flag=1", "--flag=1"),
            ("-x", "-x"),
            ("é", "'é'"),
            ("\\", "'\\'"),
            ("a=b", "a=b"),
            ("'", "\"'\""),
            ("''", "\"''\""),
            ("a'", "'a'\"'\""),
            ("'a", "\"'\"'a'"),
        ];
        for (input, want) in cases {
            assert_eq!(quote(input), want, "{input:?}");
        }
    }

    #[test]
    fn windows_is_json() {
        assert_eq!(quote_windows("a \"b\""), "\"a \\\"b\\\"\"");
    }

    #[test]
    fn appends_only_with_args() {
        assert_eq!(append_args("x", &[]), "x");
        assert_eq!(
            append_args("x", &["a b".into(), "c".into()]),
            if cfg!(windows) {
                "x \"a b\" \"c\""
            } else {
                "x 'a b' c"
            }
        );
    }
}
