use crate::error::SiteError;
use crate::markdown::html_escape;
use crate::theme::icon;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

const MAX_DRILL_BYTES: u64 = 1024 * 1024;

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, io::Error> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be a regular non-symlink file",
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts.open(path)?;
    let fmeta = file.metadata()?;
    if !fmeta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    if fmeta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[derive(Debug, Clone)]
pub struct DrillChoice {
    pub label: String,
    pub correct: bool,
    pub feedback: String,
}

#[derive(Debug, Clone)]
pub struct DrillRound {
    pub prompt: String,
    pub code: String,
    pub choices: Vec<DrillChoice>,
}

#[derive(Debug, Clone)]
pub struct Drill {
    pub slug: String,
    pub title: String,
    pub eyebrow: String,
    pub subtitle: String,
    pub gate_ref: String,
    pub rounds: Vec<DrillRound>,
}

pub fn load_drills(repo_root: &Path) -> Result<Vec<Drill>, SiteError> {
    let dir = repo_root.join("crates/sn-site/drills");
    let mut drills = Vec::new();
    for name in [
        "effects.yaml",
        "arena.yaml",
        "secrets.yaml",
        "cas.yaml",
        "ffi.yaml",
        "pqc.yaml",
        "contracts.yaml",
    ] {
        let path = dir.join(name);
        let raw = read_regular_utf8_capped(&path, MAX_DRILL_BYTES).map_err(|e| {
            SiteError::InvalidManifest(format!("Failed reading drill '{}': {e}", path.display()))
        })?;
        let d = parse_drill_yaml(&raw)?;
        if d.rounds.len() != 6 {
            return Err(SiteError::InvalidManifest(format!(
                "Drill '{name}' expected 6 rounds, got {}.",
                d.rounds.len()
            )));
        }
        drills.push(d);
    }
    Ok(drills)
}

fn is_forbidden_drill_char(c: char) -> bool {
    (c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        || crate::is_bidi_or_invisible(c)
        || matches!(
            c,
            '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180E}'
                | '\u{206A}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
        )
}

fn is_valid_drill_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else if let Some(inner) = t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        inner.to_owned()
    } else {
        t.to_owned()
    }
}

pub fn parse_drill_yaml(raw: &str) -> Result<Drill, SiteError> {
    if raw.chars().any(is_forbidden_drill_char) {
        return Err(SiteError::SecurityViolation(
            "Drill YAML contains forbidden control or invisible character.".to_owned(),
        ));
    }
    let mut slug = String::new();
    let mut title = String::new();
    let mut eyebrow = String::new();
    let mut subtitle = String::new();
    let mut gate_ref = String::new();
    let mut rounds: Vec<DrillRound> = Vec::new();
    let mut cur_round: Option<DrillRound> = None;
    let mut cur_choice: Option<DrillChoice> = None;
    let mut in_choices = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if let Some((k, v)) = trimmed.split_once(':') {
                match k.trim() {
                    "slug" => slug = unquote(v),
                    "title" => title = unquote(v),
                    "eyebrow" => eyebrow = unquote(v),
                    "subtitle" => subtitle = unquote(v),
                    "gate_ref" => gate_ref = unquote(v),
                    "rounds" => {}
                    _ => {}
                }
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- prompt:") {
            if let Some(c) = cur_choice.take()
                && let Some(r) = cur_round.as_mut()
            {
                r.choices.push(c);
            }
            if let Some(r) = cur_round.take() {
                rounds.push(r);
            }
            in_choices = false;
            cur_round = Some(DrillRound {
                prompt: unquote(rest),
                code: String::new(),
                choices: Vec::new(),
            });
            continue;
        }
        if trimmed == "choices:" {
            in_choices = true;
            continue;
        }
        if in_choices {
            if let Some(rest) = trimmed.strip_prefix("- label:") {
                if let Some(c) = cur_choice.take()
                    && let Some(r) = cur_round.as_mut()
                {
                    r.choices.push(c);
                }
                cur_choice = Some(DrillChoice {
                    label: unquote(rest),
                    correct: false,
                    feedback: String::new(),
                });
            } else if let Some(c) = cur_choice.as_mut()
                && let Some((k, v)) = trimmed.split_once(':')
            {
                match k.trim() {
                    "correct" => c.correct = v.trim() == "true",
                    "feedback" => c.feedback = unquote(v),
                    _ => {}
                }
            }
        } else if let Some(r) = cur_round.as_mut()
            && let Some((k, v)) = trimmed.split_once(':')
            && k.trim() == "code"
        {
            r.code = unquote(v);
        }
    }
    if let Some(c) = cur_choice.take()
        && let Some(r) = cur_round.as_mut()
    {
        r.choices.push(c);
    }
    if let Some(r) = cur_round.take() {
        rounds.push(r);
    }
    if !is_valid_drill_slug(&slug) {
        return Err(SiteError::InvalidManifest(format!(
            "Drill slug '{slug}' must be 1..=64 chars matching [a-z0-9_-]+."
        )));
    }
    Ok(Drill {
        slug,
        title,
        eyebrow,
        subtitle,
        gate_ref,
        rounds,
    })
}

pub fn render_drill_page(
    drill: &Drill,
    all_drills: &[Drill],
    href: &dyn Fn(&str) -> String,
) -> String {
    let mut html = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Learn</a> / {}</p>\n\
<div class=\"eyebrow\">{} {} &middot; {} &middot; 0 B JS SELF-CHECK</div>\n\
<h1>{}</h1>\n\
<p class=\"lead\">{}</p>\n\
<div class=\"alert alert-note\"><span class=\"alert-head\">{} <strong>Zero-JS Note:</strong></span> Selections score locally with CSS counters and reset when you leave this page. No data leaves your browser.</div>\n\
<div class=\"drill-form\">\n\
<div class=\"score-banner\">\
<span class=\"score-title\">{} {}</span>\
<span class=\"hud-pips\" aria-hidden=\"true\">",
        href("/"),
        href("/learn/"),
        html_escape(&drill.title),
        icon("shield"),
        html_escape(&drill.eyebrow),
        html_escape(&drill.gate_ref),
        html_escape(&drill.title),
        html_escape(&drill.subtitle),
        icon("sparkles"),
        icon("check"),
        html_escape(&drill.title),
    );
    for _ in 0..drill.rounds.len() {
        html.push_str("<span class=\"hud-pip\"></span>");
    }
    html.push_str(&format!(
        "</span><span class=\"score-counter-wrap\">Score: <span class=\"score-value\"></span> / {}</span></div>\n\
<div class=\"mastery-banner\"><span>{} All {} checks passed.</span><span class=\"badge-pill\">{}</span></div>\n",
        drill.rounds.len(),
        icon("sparkles"),
        drill.rounds.len(),
        html_escape(&drill.gate_ref),
    ));

    for (r_idx, round) in drill.rounds.iter().enumerate() {
        let code_html = if round.code.is_empty() {
            String::new()
        } else {
            format!(
                "<div class=\"code-frame\"><pre><code>{}</code></pre></div>",
                html_escape(&round.code)
            )
        };
        let mut ok_fb = String::new();
        let mut bad_fb = String::new();
        let mut choices_html = String::new();
        for (c_idx, ch) in round.choices.iter().enumerate() {
            let input_id = format!("sn-d-{}-r{}-c{}", drill.slug, r_idx + 1, c_idx + 1);
            let name = format!("sn-d-{}-r{}", drill.slug, r_idx + 1);
            let correct_attr = if ch.correct { "true" } else { "false" };
            if ch.correct && ok_fb.is_empty() {
                ok_fb = ch.feedback.clone();
            } else if !ch.correct && bad_fb.is_empty() {
                bad_fb = ch.feedback.clone();
            }
            choices_html.push_str(&format!(
                "<label class=\"choice-label\" for=\"{}\"><input class=\"choice-input\" type=\"radio\" name=\"{}\" id=\"{}\" data-correct=\"{correct_attr}\"><span>{}</span></label>\n",
                html_escape(&input_id),
                html_escape(&name),
                html_escape(&input_id),
                html_escape(&ch.label)
            ));
        }
        html.push_str(&format!(
            "<div class=\"round-card\"><fieldset><legend><span class=\"round-eyebrow\">ROUND {}</span><br>{}</legend>{code_html}<div class=\"paddle-row paddle-row--3\">{choices_html}</div>\
<div class=\"choice-feedback choice-feedback--ok\">{} <span><strong>PASS:</strong> {}</span></div>\
<div class=\"choice-feedback choice-feedback--bad\">{} <span><strong>CHECK AGAIN:</strong> {}</span></div>\
</fieldset></div>\n",
            r_idx + 1,
            html_escape(&round.prompt),
            icon("check"),
            html_escape(&ok_fb),
            icon("shield-alert"),
            html_escape(&bad_fb),
        ));
    }

    html.push_str("</div>\n<div class=\"section-head\"><div><div class=\"eyebrow\">NEXT EXERCISES</div><h2>Switch Drill Track</h2></div></div>\n<div class=\"grid grid-3\">\n");
    for d in all_drills {
        let active = if d.slug == drill.slug {
            " (Current)"
        } else {
            ""
        };
        html.push_str(&format!(
            "<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">{}</div><h3>{}{active}</h3><p class=\"muted\">{}</p></div><span class=\"card-foot\">Open Drill {}</span></a>\n",
            href(&format!("/learn/{}/", d.slug)),
            html_escape(&d.gate_ref),
            html_escape(&d.title),
            html_escape(&d.subtitle),
            icon("arrow-right"),
        ));
    }
    html.push_str("</div>\n");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn drill_reader_enforces_cap_and_rejects_symlinks() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-drills-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());
        let file = dir.join("drill.yaml");
        assert!(fs::write(&file, "slug: ok\n").is_ok());
        assert_eq!(
            read_regular_utf8_capped(&file, 64).ok().as_deref(),
            Some("slug: ok\n")
        );
        assert!(read_regular_utf8_capped(&file, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.yaml");
            assert!(symlink(&file, &link).is_ok());
            assert!(read_regular_utf8_capped(&link, 64).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_drill_yaml_validates_slug_blocks_controls_and_unquotes_single_pass() {
        assert_eq!(unquote(r#""a\\nb\t\"c""#), "a\\nb\t\"c");
        assert!(parse_drill_yaml("slug: \"../evil\"\ntitle: \"x\"\n").is_err());
        assert!(parse_drill_yaml("slug: \"BadSlug\"\ntitle: \"x\"\n").is_err());
        assert!(parse_drill_yaml("slug: \"ok\"\ntitle: \"x\u{202E}\"\n").is_err());
        assert!(parse_drill_yaml("slug: \"ok\"\ntitle: \"x\u{3164}\"\n").is_err());
        assert!(parse_drill_yaml("slug: \"ok\"\ntitle: \"x\x07\"\n").is_err());
        let ok = parse_drill_yaml("slug: \"demo_1\"\ntitle: \"Demo\\\\nTitle\"\n");
        assert!(matches!(ok, Ok(ref d) if d.slug == "demo_1" && d.title == "Demo\\nTitle"));
    }
}
