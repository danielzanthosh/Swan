/// Formats Swan source code with 4-space indentation, trimmed trailing whitespace,
/// removed redundant semicolons, and at most one consecutive blank line.
pub fn format_source(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut indent: usize = 0;
    let mut prev_blank = false;

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !prev_blank && !out.is_empty() {
                out.push('\n');
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;

        let line = strip_trailing_semi(trimmed);

        let leading_closes = line.chars().take_while(|&c| c == '}').count();
        let line_indent = indent.saturating_sub(leading_closes);

        for _ in 0..line_indent {
            out.push_str("    ");
        }
        out.push_str(line);
        out.push('\n');

        let (opens, closes) = count_braces_outside_strings(line);
        indent = indent.saturating_add(opens).saturating_sub(closes);
    }

    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

fn strip_trailing_semi(line: &str) -> &str {
    if line.starts_with("//") || line.starts_with("/*") {
        return line;
    }
    line.strip_suffix(';').map(str::trim_end).unwrap_or(line)
}

fn count_braces_outside_strings(line: &str) -> (usize, usize) {
    let mut opens = 0usize;
    let mut closes = 0usize;
    let mut in_string = false;
    let mut in_char = false;
    let mut escaped = false;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if !in_string && !in_char && c == '/' && chars.get(i + 1) == Some(&'/') {
            break;
        }
        if (in_string || in_char) && c == '\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if !in_char && c == '"' {
            in_string = !in_string;
        } else if !in_string && c == '\'' {
            in_char = !in_char;
        } else if !in_string && !in_char {
            if c == '{' {
                opens += 1;
            } else if c == '}' {
                closes += 1;
            }
        }
        i += 1;
    }
    (opens, closes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_indentation_and_semicolons() {
        let raw = "main() {\nx := 1;\n\n\nif true {\nprint(x);\n}\n}\n";
        let expected = "main() {\n    x := 1\n\n    if true {\n        print(x)\n    }\n}\n";
        assert_eq!(format_source(raw), expected);
    }
}
