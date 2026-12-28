use crate::markdown::html_escape;

fn find_info_attr<'a>(rest: &'a str, needle: &str) -> Option<&'a str> {
    let mut search_from = 0usize;
    while let Some(rel) = rest[search_from..].find(needle) {
        let pos = search_from + rel;
        if pos == 0 || rest.as_bytes()[pos - 1].is_ascii_whitespace() {
            return Some(&rest[pos + needle.len()..]);
        }
        search_from = pos + needle.len();
    }
    None
}

/// Parse a fenced code block info string into `(lang, optional title)`.
pub fn parse_info_string(info: &str) -> (&str, Option<&str>) {
    let trimmed = info.trim();
    if trimmed.is_empty() {
        return ("text", None);
    }
    let (lang, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((l, r)) => (l, r.trim()),
        None => (trimmed, ""),
    };
    let title = if let Some(after) = find_info_attr(rest, "title=\"") {
        after.find('"').map(|end| &after[..end])
    } else if let Some(after) = find_info_attr(rest, "title=") {
        Some(after.split_whitespace().next().unwrap_or(after))
    } else {
        None
    };
    (lang, title)
}

/// Render a fenced code block with zero-dependency pure-Rust syntax highlighting.
pub fn highlight_code(info: &str, code: &str) -> String {
    let (lang_raw, title_opt) = parse_info_string(info);
    let lang = lang_raw.to_ascii_lowercase();
    let is_shell = matches!(lang.as_str(), "sh" | "bash" | "shell" | "console" | "zsh");
    let has_prompt = is_shell && code.lines().any(|l| l.trim_start().starts_with("$ "));

    let inner = match lang.as_str() {
        "sn" | "shulni" => highlight_sn(code),
        "c" | "c11" | "h" => highlight_c11(code),
        "ebnf" | "lark" => highlight_ebnf(code),
        "rust" | "rs" => highlight_rust(code),
        "toml" => highlight_toml(code),
        "yaml" | "yml" => highlight_yaml(code),
        "json" | "jsonc" => highlight_json(code),
        "diff" | "patch" => highlight_diff(code),
        "sh" | "bash" | "shell" | "console" | "zsh" => highlight_shell(code, has_prompt),
        _ => html_escape(code),
    };

    let frame_cls = if has_prompt {
        "code-frame cli-card"
    } else {
        "code-frame"
    };
    let title_html = match title_opt {
        Some(t) if !t.is_empty() => format!("<span class=\"code-title\">{}</span>", html_escape(t)),
        _ => String::new(),
    };
    let hint_html = if has_prompt {
        "<span class=\"cli-hint\">Click command to select</span>"
    } else {
        ""
    };
    let label = if lang_raw.is_empty() {
        "text"
    } else {
        lang_raw
    };

    format!(
        "<div class=\"{frame_cls}\"><div class=\"code-head\"><span class=\"code-lang\">{}</span>{title_html}{hint_html}</div><pre><code>{inner}</code></pre></div>\n",
        html_escape(label)
    )
}

fn push_span(out: &mut String, cls: &str, text: &str) {
    out.push_str("<span class=\"");
    out.push_str(cls);
    out.push_str("\">");
    out.push_str(&html_escape(text));
    out.push_str("</span>");
}

fn highlight_sn(code: &str) -> String {
    const KWS: &[&str] = &[
        "const", "else", "ensures", "enum", "extern", "false", "fn", "if", "let", "loop", "match",
        "pub", "requires", "return", "struct", "true", "while",
    ];
    const FORBIDDEN: &[&str] = &[
        "async", "await", "dyn", "goto", "macro", "setjmp", "unsafe", "yield",
    ];
    const TYPES: &[&str] = &[
        "ArenaSlice",
        "Bool",
        "Bytes",
        "F32",
        "F64",
        "I8",
        "I16",
        "I32",
        "I64",
        "Option",
        "Result",
        "Secret",
        "Slice",
        "Str",
        "U8",
        "U16",
        "U32",
        "U64",
        "Unit",
    ];
    const EFFECTS: &[&str] = &[
        "Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer",
    ];

    let chars: Vec<char> = code.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    let mut after_fn = false;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            push_span(&mut out, "syn-cmt", &slice(&chars, start, i));
            continue;
        }
        if ch == '@' {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | ':'))
            {
                i += 1;
            }
            push_span(&mut out, "syn-mac", &slice(&chars, start, i));
            continue;
        }
        if ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_span(&mut out, "syn-str", &slice(&chars, start, i));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            push_span(&mut out, "syn-num", &slice(&chars, start, i));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word = slice(&chars, start, i);
            if after_fn {
                push_span(&mut out, "syn-fn", &word);
                after_fn = false;
            } else if FORBIDDEN.contains(&word.as_str()) {
                push_span(&mut out, "syn-del", &word);
            } else if KWS.contains(&word.as_str()) {
                push_span(&mut out, "syn-kw", &word);
                after_fn = word == "fn";
            } else if EFFECTS.contains(&word.as_str()) {
                push_span(&mut out, "syn-attr", &word);
            } else if TYPES.contains(&word.as_str())
                || word.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            {
                push_span(&mut out, "syn-ty", &word);
            } else if i < chars.len() && chars[i] == '(' {
                push_span(&mut out, "syn-fn", &word);
            } else {
                out.push_str(&html_escape(&word));
            }
            continue;
        }
        if matches!(
            ch,
            '!' | '?' | '=' | '-' | '>' | '<' | '&' | '|' | '+' | '*' | ':' | '%'
        ) {
            push_span(&mut out, "syn-op", &ch.to_string());
        } else {
            out.push_str(&html_escape(&ch.to_string()));
        }
        if !ch.is_whitespace() {
            after_fn = false;
        }
        i += 1;
    }
    out
}

fn highlight_c11(code: &str) -> String {
    const KWS: &[&str] = &[
        "break",
        "case",
        "const",
        "continue",
        "default",
        "do",
        "else",
        "enum",
        "extern",
        "for",
        "if",
        "inline",
        "offsetof",
        "return",
        "sizeof",
        "static",
        "struct",
        "switch",
        "typedef",
        "union",
        "void",
        "volatile",
        "while",
        "_Static_assert",
        "true",
        "false",
    ];
    const TYPES: &[&str] = &[
        "bool",
        "char",
        "double",
        "float",
        "int",
        "int8_t",
        "int16_t",
        "int32_t",
        "int64_t",
        "size_t",
        "uint8_t",
        "uint16_t",
        "uint32_t",
        "uint64_t",
        "uintptr_t",
    ];

    let chars: Vec<char> = code.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(code.len().saturating_mul(2));

    while i < chars.len() {
        let ch = chars[i];
        if ch == '#' && (i == 0 || chars[i - 1] == '\n') {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            push_span(&mut out, "syn-mac", &slice(&chars, start, i));
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            push_span(&mut out, "syn-cmt", &slice(&chars, start, i));
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            push_span(&mut out, "syn-cmt", &slice(&chars, start, i));
            continue;
        }
        if ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_span(&mut out, "syn-str", &slice(&chars, start, i));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            push_span(&mut out, "syn-num", &slice(&chars, start, i));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word = slice(&chars, start, i);
            if KWS.contains(&word.as_str()) {
                push_span(&mut out, "syn-kw", &word);
            } else if TYPES.contains(&word.as_str())
                || word.starts_with("Frame_")
                || word.starts_with("srx_")
                || word.ends_with("_t")
            {
                push_span(&mut out, "syn-ty", &word);
            } else if i < chars.len() && chars[i] == '(' {
                push_span(&mut out, "syn-fn", &word);
            } else {
                out.push_str(&html_escape(&word));
            }
            continue;
        }
        out.push_str(&html_escape(&ch.to_string()));
        i += 1;
    }
    out
}

fn highlight_ebnf(code: &str) -> String {
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    for line in code.split_inclusive('\n') {
        let (content, nl) = match line.strip_suffix('\n') {
            Some(c) => (c, "\n"),
            None => (line, ""),
        };
        let trimmed = content.trim_start();
        if trimmed.starts_with("//") {
            push_span(&mut out, "syn-cmt", content);
        } else if let Some((lhs, rhs)) = content.split_once(':') {
            let is_upper = lhs
                .trim()
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == '_');
            push_span(&mut out, if is_upper { "syn-ty" } else { "syn-prop" }, lhs);
            push_span(&mut out, "syn-op", ":");
            highlight_ebnf_rhs(&mut out, rhs);
        } else {
            highlight_ebnf_rhs(&mut out, content);
        }
        out.push_str(nl);
    }
    out
}

fn highlight_ebnf_rhs(out: &mut String, rhs: &str) {
    let chars: Vec<char> = rhs.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < chars.len() {
                i += 1;
            }
            push_span(out, "syn-str", &slice(&chars, start, i));
        } else if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            push_span(out, "syn-cmt", &slice(&chars, i, chars.len()));
            break;
        } else if ch == '/' && i + 1 < chars.len() && chars[i + 1] != '/' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '/' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < chars.len() {
                i += 1;
            }
            push_span(out, "syn-num", &slice(&chars, start, i));
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word = slice(&chars, start, i);
            if word.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
                push_span(out, "syn-ty", &word);
            } else {
                push_span(out, "syn-fn", &word);
            }
        } else if matches!(ch, '|' | '*' | '+' | '?' | '(' | ')') {
            push_span(out, "syn-op", &ch.to_string());
            i += 1;
        } else {
            out.push_str(&html_escape(&ch.to_string()));
            i += 1;
        }
    }
}

fn highlight_rust(code: &str) -> String {
    const KWS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true",
        "type", "unsafe", "use", "where", "while",
    ];
    const TYPES: &[&str] = &[
        "bool", "char", "f32", "f64", "i8", "i16", "i32", "i64", "i128", "isize", "str", "u8",
        "u16", "u32", "u64", "u128", "usize", "Option", "Result", "Some", "None", "Ok", "Err",
        "String", "Vec", "Box", "Arc", "Rc", "Self",
    ];

    let chars: Vec<char> = code.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    let mut after_fn = false;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            push_span(&mut out, "syn-cmt", &slice(&chars, start, i));
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            push_span(&mut out, "syn-cmt", &slice(&chars, start, i));
            continue;
        }
        if ch == '#' && i + 1 < chars.len() && (chars[i + 1] == '[' || chars[i + 1] == '!') {
            let start = i;
            let mut depth = 0i32;
            let mut in_str = false;
            while i < chars.len() {
                if in_str {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        in_str = false;
                    }
                    i += 1;
                    continue;
                }
                if chars[i] == '"' {
                    in_str = true;
                } else if chars[i] == '[' {
                    depth += 1;
                } else if chars[i] == ']' {
                    depth -= 1;
                    if depth <= 0 {
                        i += 1;
                        break;
                    }
                }
                if chars[i] == '\n' && depth == 0 {
                    break;
                }
                i += 1;
            }
            push_span(&mut out, "syn-prop", &slice(&chars, start, i));
            continue;
        }
        if ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_span(&mut out, "syn-str", &slice(&chars, start, i));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            push_span(&mut out, "syn-num", &slice(&chars, start, i));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word = slice(&chars, start, i);
            if i < chars.len() && chars[i] == '!' && !KWS.contains(&word.as_str()) {
                i += 1;
                push_span(&mut out, "syn-mac", &format!("{word}!"));
                after_fn = false;
            } else if after_fn {
                push_span(&mut out, "syn-fn", &word);
                after_fn = false;
            } else if KWS.contains(&word.as_str()) {
                push_span(&mut out, "syn-kw", &word);
                after_fn = word == "fn";
            } else if TYPES.contains(&word.as_str())
                || word.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            {
                push_span(&mut out, "syn-ty", &word);
            } else if i < chars.len() && chars[i] == '(' {
                push_span(&mut out, "syn-fn", &word);
            } else {
                out.push_str(&html_escape(&word));
            }
            continue;
        }
        if matches!(ch, '=' | '-' | '>' | '<' | '&' | '|' | '+' | '*' | ':') {
            push_span(&mut out, "syn-op", &ch.to_string());
        } else {
            out.push_str(&html_escape(&ch.to_string()));
        }
        if !ch.is_whitespace() {
            after_fn = false;
        }
        i += 1;
    }
    out
}

fn highlight_toml(code: &str) -> String {
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    for line in code.split_inclusive('\n') {
        let (content, nl) = match line.strip_suffix('\n') {
            Some(c) => (c, "\n"),
            None => (line, ""),
        };
        let trimmed = content.trim_start();
        let indent = &content[..content.len() - trimmed.len()];
        out.push_str(indent);
        if trimmed.starts_with('#') {
            push_span(&mut out, "syn-cmt", trimmed);
        } else if trimmed.starts_with('[') && trimmed.ends_with(']') {
            push_span(&mut out, "syn-ty", trimmed);
        } else if let Some((k, v)) = trimmed.split_once('=') {
            push_span(&mut out, "syn-prop", k.trim_end());
            out.push(' ');
            push_span(&mut out, "syn-op", "=");
            out.push(' ');
            highlight_scalar(&mut out, v.trim_start());
        } else {
            out.push_str(&html_escape(trimmed));
        }
        out.push_str(nl);
    }
    out
}

fn highlight_yaml(code: &str) -> String {
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    for line in code.split_inclusive('\n') {
        let (content, nl) = match line.strip_suffix('\n') {
            Some(c) => (c, "\n"),
            None => (line, ""),
        };
        let trimmed = content.trim_start();
        let indent = &content[..content.len() - trimmed.len()];
        out.push_str(indent);
        if trimmed.starts_with('#') {
            push_span(&mut out, "syn-cmt", trimmed);
        } else if let Some((k, v)) = trimmed.split_once(':') {
            if let Some(rest_key) = k.strip_prefix("- ") {
                push_span(&mut out, "syn-op", "- ");
                push_span(&mut out, "syn-prop", rest_key);
            } else {
                push_span(&mut out, "syn-prop", k);
            }
            push_span(&mut out, "syn-op", ":");
            if !v.is_empty() {
                let ws_len = v.len() - v.trim_start().len();
                out.push_str(&v[..ws_len]);
                highlight_scalar(&mut out, v.trim_start());
            }
        } else if let Some(item) = trimmed.strip_prefix("- ") {
            push_span(&mut out, "syn-op", "- ");
            highlight_scalar(&mut out, item);
        } else {
            out.push_str(&html_escape(trimmed));
        }
        out.push_str(nl);
    }
    out
}

fn highlight_json(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let raw = slice(&chars, start, i);
            let mut look = i;
            while look < chars.len() && chars[look].is_whitespace() {
                look += 1;
            }
            if look < chars.len() && chars[look] == ':' {
                push_span(&mut out, "syn-prop", &raw);
            } else {
                push_span(&mut out, "syn-str", &raw);
            }
            continue;
        }
        if ch.is_ascii_digit()
            || (ch == '-' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '.' | '+' | '-'))
            {
                i += 1;
            }
            push_span(&mut out, "syn-num", &slice(&chars, start, i));
            continue;
        }
        if ch.is_ascii_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            let w = slice(&chars, start, i);
            if matches!(w.as_str(), "true" | "false" | "null") {
                push_span(&mut out, "syn-kw", &w);
            } else {
                out.push_str(&html_escape(&w));
            }
            continue;
        }
        out.push_str(&html_escape(&ch.to_string()));
        i += 1;
    }
    out
}

fn highlight_shell(code: &str, has_prompt: bool) -> String {
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    for line in code.split_inclusive('\n') {
        let (content, nl) = match line.strip_suffix('\n') {
            Some(c) => (c, "\n"),
            None => (line, ""),
        };
        let trimmed = content.trim_start();
        if trimmed.starts_with('#') {
            push_span(&mut out, "syn-cmt", content);
        } else if has_prompt && let Some(cmd) = trimmed.strip_prefix("$ ") {
            out.push_str("<span class=\"cli-line\"><span class=\"cli-cmd\">");
            highlight_shell_tokens(&mut out, cmd);
            out.push_str("</span></span>");
        } else {
            highlight_shell_tokens(&mut out, content);
        }
        out.push_str(nl);
    }
    out
}

fn highlight_shell_tokens(out: &mut String, line: &str) {
    for (idx, part) in line.split(' ').enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        if part.starts_with('-') && part.len() > 1 {
            push_span(out, "syn-prop", part);
        } else if part.starts_with('"') || part.starts_with('\'') {
            push_span(out, "syn-str", part);
        } else if matches!(part, "cargo" | "git" | "srx-sn" | "sn-site" | "rustup") {
            push_span(out, "syn-fn", part);
        } else if matches!(part, "&&" | "||" | "|" | ">" | ">>") {
            push_span(out, "syn-op", part);
        } else {
            out.push_str(&html_escape(part));
        }
    }
}

fn highlight_diff(code: &str) -> String {
    let mut out = String::with_capacity(code.len().saturating_mul(2));
    for line in code.split_inclusive('\n') {
        let (content, nl) = match line.strip_suffix('\n') {
            Some(c) => (c, "\n"),
            None => (line, ""),
        };
        if content.starts_with('+') && !content.starts_with("+++") {
            push_span(&mut out, "syn-add", content);
        } else if content.starts_with('-') && !content.starts_with("---") {
            push_span(&mut out, "syn-del", content);
        } else if content.starts_with("@@") {
            push_span(&mut out, "syn-ty", content);
        } else if content.starts_with("diff ") || content.starts_with("index ") {
            push_span(&mut out, "syn-cmt", content);
        } else {
            out.push_str(&html_escape(content));
        }
        out.push_str(nl);
    }
    out
}

fn highlight_scalar(out: &mut String, val: &str) {
    if val.starts_with('"') || val.starts_with('\'') {
        push_span(out, "syn-str", val);
    } else if matches!(val, "true" | "false" | "null" | "~") {
        push_span(out, "syn-kw", val);
    } else if val
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '-')
        && val
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        push_span(out, "syn-num", val);
    } else {
        out.push_str(&html_escape(val));
    }
}

fn slice(chars: &[char], start: usize, end: usize) -> String {
    chars[start..end].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_ebnf_renders_inline_double_slash_as_comment() {
        let html = highlight_code("ebnf", "rule: IDENT // inline note");
        assert!(html.contains("<span class=\"syn-cmt\">// inline note</span>"));
        assert!(!html.contains("<span class=\"syn-num\">/ inline note</span>"));
    }

    #[test]
    fn highlight_rust_preserves_closing_bracket_inside_attribute_string() {
        let html = highlight_code("rust", "#[doc = \"a]b\"]\nfn f() {}");
        assert!(html.contains("<span class=\"syn-prop\">#[doc = &quot;a]b&quot;]</span>"));
    }

    #[test]
    fn parse_info_string_requires_whitespace_boundary_for_title() {
        assert_eq!(parse_info_string("rust subtitle=\"nope\""), ("rust", None));
        assert_eq!(
            parse_info_string("rust subtitle=\"nope\" title=\"ok.rs\""),
            ("rust", Some("ok.rs"))
        );
        assert_eq!(
            parse_info_string("sn title=main.sn"),
            ("sn", Some("main.sn"))
        );
    }
}
