//! Cargo builds `src/plain/`, and Rattle the `.rt` files. They are the same code but for the contracts.

/// The lines of code, without contracts, comments, and how they are laid out.
fn code(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(line) = rest.lines().next() {
        let trimmed = line.trim();
        let word = trimmed.split([' ', '(', ';']).next().unwrap();
        if ["ghost", "ensures", "requires", "prove!"].contains(&word) {
            // Up to the end of its braces, and of a `ghost` line's other ones.
            let (mut depth, mut end) = (0, 0);
            for (at, c) in rest.char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                let is_over = depth == 0 && if word == "ghost" || word == "prove!" { c == ';' } else { c == '}' };
                if is_over {
                    end = at + 1;
                    break;
                }
            }
            assert!(end > 0, "{line}");
            rest = &rest[end..];
            continue;
        }
        if !trimmed.starts_with("//") && !trimmed.starts_with("#![dialect") && trimmed != "#[never_panics]" {
            out.push_str(trimmed);
        }
        rest = rest.get(line.len() + 1..).unwrap_or("");
    }
    out.split_whitespace().collect::<String>()
}

#[test]
fn twins_are_the_same() {
    for name in ["bytes", "token", "method", "request", "response", "status", "version", "h1/buffer", "h1/chunk", "h1/decode", "h1/framing", "h1/head", "header/name", "header/value"] {
        let read = |path: String| std::fs::read_to_string(path).unwrap();
        let proved = read(format!("../src/{name}.rt"));
        let plain = read(format!("../src/plain/{name}.rs"));
        assert!(!plain.contains("ensures"));
        // A type with these has the usual laws of `==` and its like for a proved program.
        let proved = proved.replace("use std::lang::rust::native;\n", "").replace("native::", "");
        let (proved, plain) = (code(&proved), code(&plain));
        assert!(plain.len() > 300);
        assert!(proved == plain, "{name}");
    }
}
