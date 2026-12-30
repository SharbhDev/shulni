use crate::error::SiteError;
pub(crate) use crate::{ensure_real_dir, write_regular_atomic};
use std::env;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssAssetManifestEntry {
    pub path: String,
    pub raw_bytes: u64,
    pub gzip_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct ModuleManifestEntry {
    pub slug: String,
    pub wave: String,
    pub source_path: String,
    pub source_sha256: String,
    pub c11_sha256: String,
    pub abi_parity: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct BuildManifest {
    pub target: String,
    pub security_header_mode: String,
    pub git_sha: String,
    pub version: String,
    pub origin: String,
    pub base_path: String,
    pub route_count: usize,
    pub js_file_count: usize,
    pub wasm_file_count: usize,
    pub broken_link_count: usize,
    pub max_page_gzip_bytes: usize,
    pub total_bytes: u64,
    pub stdlib_index_tokens: usize,
    pub ebnf_rule_count: usize,
    pub gate_count: usize,
    pub g2_task_count: usize,
    pub toolchain_target_count: usize,
    pub cli_commands: usize,
    pub diagnostics: usize,
    pub nx_css_sha256: String,
    pub tier1_js_bytes: u64,
    pub design_system_version: String,
    pub webfont_mode: String,
    pub webfont_total_bytes: u64,
    pub css_assets: Vec<CssAssetManifestEntry>,
    pub arcade_wasm_gzip_bytes: Option<usize>,
    pub arcade_boot_js_gzip_bytes: Option<usize>,
    pub flagship_wasm_gzip_bytes: Option<usize>,
    pub flagship_boot_js_gzip_bytes: Option<usize>,
    pub sn_modules: Vec<ModuleManifestEntry>,
}

impl BuildManifest {
    pub fn to_json_string(&self) -> String {
        let mut s = String::from("{\n");
        push_num(&mut s, "schema_version", 2, true);
        push_str(&mut s, "pillar", "shulni", true);
        push_str(&mut s, "license", "Apache-2.0", true);
        push_str(&mut s, "maturity", "pre_ga", true);
        push_str(&mut s, "rss_path", "/rss.xml", true);
        push_str(&mut s, "llms_path", "/llms.txt", true);
        s.push_str("  \"json_ld_enabled\": true,\n");
        push_str(&mut s, "target", &self.target, true);
        push_str(
            &mut s,
            "security_header_mode",
            &self.security_header_mode,
            true,
        );
        push_str(&mut s, "git_sha", &self.git_sha, true);
        push_str(&mut s, "version", &self.version, true);
        push_str(&mut s, "origin", &self.origin, true);
        push_str(&mut s, "base_path", &self.base_path, true);
        push_num(&mut s, "route_count", self.route_count as u64, true);
        push_num(&mut s, "js_file_count", self.js_file_count as u64, true);
        push_num(&mut s, "wasm_file_count", self.wasm_file_count as u64, true);
        push_num(
            &mut s,
            "broken_link_count",
            self.broken_link_count as u64,
            true,
        );
        push_num(
            &mut s,
            "max_page_gzip_bytes",
            self.max_page_gzip_bytes as u64,
            true,
        );
        push_num(&mut s, "total_bytes", self.total_bytes, true);
        push_num(
            &mut s,
            "stdlib_index_tokens",
            self.stdlib_index_tokens as u64,
            true,
        );
        push_num(&mut s, "ebnf_rule_count", self.ebnf_rule_count as u64, true);
        push_num(&mut s, "gate_count", self.gate_count as u64, true);
        push_num(&mut s, "g2_task_count", self.g2_task_count as u64, true);
        push_num(
            &mut s,
            "toolchain_target_count",
            self.toolchain_target_count as u64,
            true,
        );
        push_num(&mut s, "cli_commands", self.cli_commands as u64, true);
        push_num(&mut s, "diagnostics", self.diagnostics as u64, true);
        push_str(&mut s, "nx_css_sha256", &self.nx_css_sha256, true);
        push_num(&mut s, "tier1_js_bytes", self.tier1_js_bytes, true);
        push_str(
            &mut s,
            "design_system_version",
            &self.design_system_version,
            true,
        );
        push_str(&mut s, "webfont_mode", &self.webfont_mode, true);
        push_num(
            &mut s,
            "webfont_total_bytes",
            self.webfont_total_bytes,
            true,
        );
        s.push_str("  \"css_assets\": [\n");
        for (idx, a) in self.css_assets.iter().enumerate() {
            s.push_str("    {\n");
            s.push_str(&format!("      \"path\": \"{}\",\n", json_escape(&a.path)));
            s.push_str(&format!("      \"raw_bytes\": {},\n", a.raw_bytes));
            s.push_str(&format!("      \"gzip_bytes\": {},\n", a.gzip_bytes));
            s.push_str(&format!(
                "      \"sha256\": \"{}\"\n",
                json_escape(&a.sha256)
            ));
            s.push_str(if idx + 1 < self.css_assets.len() {
                "    },\n"
            } else {
                "    }\n"
            });
        }
        s.push_str("  ],\n");
        if let Some(gz) = self.arcade_wasm_gzip_bytes {
            push_num(&mut s, "arcade_wasm_gzip_bytes", gz as u64, true);
        }
        if let Some(gz) = self.arcade_boot_js_gzip_bytes {
            push_num(&mut s, "arcade_boot_js_gzip_bytes", gz as u64, true);
        }
        if let Some(gz) = self.flagship_wasm_gzip_bytes {
            push_num(&mut s, "flagship_wasm_gzip_bytes", gz as u64, true);
        }
        if let Some(gz) = self.flagship_boot_js_gzip_bytes {
            push_num(&mut s, "flagship_boot_js_gzip_bytes", gz as u64, true);
        }
        s.push_str("  \"sn_modules\": [\n");
        for (idx, m) in self.sn_modules.iter().enumerate() {
            s.push_str("    {\n");
            s.push_str(&format!("      \"slug\": \"{}\",\n", json_escape(&m.slug)));
            s.push_str(&format!("      \"wave\": \"{}\",\n", json_escape(&m.wave)));
            s.push_str(&format!(
                "      \"source_path\": \"{}\",\n",
                json_escape(&m.source_path)
            ));
            s.push_str(&format!(
                "      \"source_sha256\": \"{}\",\n",
                json_escape(&m.source_sha256)
            ));
            s.push_str(&format!(
                "      \"c11_sha256\": \"{}\",\n",
                json_escape(&m.c11_sha256)
            ));
            let parity = match m.abi_parity {
                Some(true) => "true",
                Some(false) => "false",
                None => "null",
            };
            s.push_str(&format!("      \"abi_parity\": {parity}\n"));
            s.push_str(if idx + 1 < self.sn_modules.len() {
                "    },\n"
            } else {
                "    }\n"
            });
        }
        s.push_str("  ]\n}\n");
        s
    }

    pub fn write_to(&self, out_dir: &Path) -> Result<(), SiteError> {
        ensure_real_dir(out_dir)?;
        write_regular_atomic(
            &out_dir.join("build-manifest.json"),
            self.to_json_string().as_bytes(),
        )?;
        Ok(())
    }
}

fn push_str(out: &mut String, key: &str, val: &str, comma: bool) {
    out.push_str(&format!("  \"{key}\": \"{}\"", json_escape(val)));
    if comma {
        out.push(',');
    }
    out.push('\n');
}

fn push_num(out: &mut String, key: &str, val: u64, comma: bool) {
    out.push_str(&format!("  \"{key}\": {val}"));
    if comma {
        out.push(',');
    }
    out.push('\n');
}

pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{007F}' || ('\u{0080}'..='\u{009F}').contains(&c) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if crate::is_bidi_or_invisible(c) => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn sanitize_git_sha(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !(7..=64).contains(&trimmed.len()) {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

pub fn resolve_git_sha(repo_root: &Path) -> String {
    if let Ok(sha) = env::var("SRX_GIT_SHA")
        && let Some(clean) = sanitize_git_sha(&sha)
    {
        return clean;
    }
    if let Ok(sha) = env::var("GITHUB_SHA")
        && let Some(clean) = sanitize_git_sha(&sha)
    {
        return clean;
    }
    if let Ok(output) = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo_root)
        .output()
        && output.status.success()
        && let Ok(text) = String::from_utf8(output.stdout)
        && let Some(clean) = sanitize_git_sha(&text)
    {
        return clean;
    }
    "unknown".to_owned()
}

fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn is_valid_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    if !(b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit))
    {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        s[0..4].parse::<u32>(),
        s[5..7].parse::<u32>(),
        s[8..10].parse::<u32>(),
    ) else {
        return false;
    };
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    (1..=max_day).contains(&day)
}

/// Converts Unix epoch seconds (non-negative) to `YYYY-MM-DD` (UTC, Howard Hinnant civil-from-days).
fn unix_epoch_to_iso_date(secs: i64) -> Option<String> {
    if secs < 0 {
        return None;
    }
    let days = secs.div_euclid(86_400);
    let z = days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    if !(0..=9999).contains(&year) {
        return None;
    }
    Some(format!("{year:04}-{m:02}-{d:02}"))
}

fn extract_latest_changelog_iso_date(changelog_md: &str) -> Option<String> {
    let mut latest: Option<String> = None;
    for line in changelog_md.lines() {
        if let Some(rest) = line.strip_prefix("## [")
            && let Some((_, d)) = rest.split_once("] - ")
        {
            let cand = d.trim();
            if is_valid_iso_date(cand) && latest.as_deref().is_none_or(|prev| cand > prev) {
                latest = Some(cand.to_owned());
            }
        }
    }
    latest
}

fn parse_source_date_epoch(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secs = trimmed.parse::<i64>().ok()?;
    unix_epoch_to_iso_date(secs)
}

/// Resolves deterministic O(1) sitemap `<lastmod>` date (`YYYY-MM-DD`).
/// Order: `SOURCE_DATE_EPOCH` -> `git show -s --format=%cs HEAD` -> latest `CHANGELOG.md` date.
pub fn resolve_sitemap_lastmod(repo_root: &Path, changelog_md: &str) -> Option<String> {
    if let Ok(raw) = env::var("SOURCE_DATE_EPOCH")
        && let Some(date) = parse_source_date_epoch(&raw)
    {
        return Some(date);
    }
    if let Ok(output) = Command::new("git")
        .args(["show", "-s", "--format=%cs", "HEAD"])
        .current_dir(repo_root)
        .output()
        && output.status.success()
        && let Ok(text) = String::from_utf8(output.stdout)
    {
        let trimmed = text.trim();
        if is_valid_iso_date(trimmed) {
            return Some(trimmed.to_owned());
        }
    }
    extract_latest_changelog_iso_date(changelog_md)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-site-manifest-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn build_manifest_emits_schema_v2_and_preserves_additive_pillar_keys() {
        let m = BuildManifest {
            target: "website".to_owned(),
            security_header_mode: "http_headers".to_owned(),
            git_sha: "abcdef123456".to_owned(),
            version: "0.0.1".to_owned(),
            origin: "https://shulni.dev".to_owned(),
            base_path: "/".to_owned(),
            route_count: 1,
            js_file_count: 0,
            wasm_file_count: 0,
            broken_link_count: 0,
            max_page_gzip_bytes: 100,
            total_bytes: 1000,
            stdlib_index_tokens: 10,
            ebnf_rule_count: 5,
            gate_count: 25,
            g2_task_count: 30,
            toolchain_target_count: 6,
            cli_commands: 25,
            diagnostics: 113,
            nx_css_sha256: "0".repeat(64),
            tier1_js_bytes: 0,
            design_system_version: "editorial-v3".to_owned(),
            webfont_mode: "editorial-system".to_owned(),
            webfont_total_bytes: 0,
            css_assets: vec![CssAssetManifestEntry {
                path: "assets/site.0123456789ab.css".to_owned(),
                raw_bytes: 1000,
                gzip_bytes: 250,
                sha256: "a".repeat(64),
            }],
            arcade_wasm_gzip_bytes: None,
            arcade_boot_js_gzip_bytes: None,
            flagship_wasm_gzip_bytes: None,
            flagship_boot_js_gzip_bytes: None,
            sn_modules: Vec::new(),
        };
        let json = m.to_json_string();
        for needle in [
            "\"schema_version\": 2",
            "\"pillar\": \"shulni\"",
            "\"license\": \"Apache-2.0\"",
            "\"maturity\": \"pre_ga\"",
            "\"rss_path\": \"/rss.xml\"",
            "\"llms_path\": \"/llms.txt\"",
            "\"json_ld_enabled\": true",
            "\"cli_commands\": 25",
            "\"diagnostics\": 113",
            "\"nx_css_sha256\":",
            "\"tier1_js_bytes\": 0",
            "\"css_assets\": [",
            "\"path\": \"assets/site.0123456789ab.css\"",
            "\"raw_bytes\": 1000",
            "\"gzip_bytes\": 250",
        ] {
            assert!(json.contains(needle), "missing {needle} in {json}");
        }
    }

    #[test]
    fn write_regular_atomic_writes_file_cleanly() {
        let dir = unique_temp_dir("ok");
        assert!(ensure_real_dir(&dir).is_ok());
        let p = dir.join("build-manifest.json");
        assert!(write_regular_atomic(&p, b"{}\n").is_ok());
        assert_eq!(fs::read(&p).ok().as_deref(), Some(&b"{}\n"[..]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_regular_atomic_rejects_symlink_target() {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym");
        let _ = fs::create_dir_all(&dir);
        let outside = dir.join("outside.txt");
        let _ = fs::write(&outside, b"keep");
        let link = dir.join("build-manifest.json");
        let _ = symlink(&outside, &link);
        assert!(write_regular_atomic(&link, b"overwrite").is_err());
        assert_eq!(fs::read(&outside).ok().as_deref(), Some(&b"keep"[..]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sitemap_lastmod_converts_epoch_and_parses_changelog() {
        assert_eq!(unix_epoch_to_iso_date(0).as_deref(), Some("1970-01-01"));
        assert_eq!(
            unix_epoch_to_iso_date(1_766_851_200).as_deref(),
            Some("2025-12-27")
        );
        assert_eq!(
            extract_latest_changelog_iso_date("## [0.0.1] - 2026-12-25\n## [0.0.0] - 2026-01-01\n")
                .as_deref(),
            Some("2026-12-25")
        );
    }

    #[test]
    fn sanitize_git_sha_and_is_valid_iso_date_reject_invalid_inputs() {
        assert_eq!(
            sanitize_git_sha("  deadbeef1234\n").as_deref(),
            Some("deadbeef1234")
        );
        for bad in [
            "",
            "abc123",
            "deadbeef\u{202E}",
            "dead beef",
            "dead;beef",
            &"a".repeat(65),
        ] {
            assert_eq!(sanitize_git_sha(bad), None, "must reject sha: {bad:?}");
        }

        assert!(is_valid_iso_date("2024-02-29"));
        assert!(is_valid_iso_date("2026-12-28"));
        assert!(is_valid_iso_date("2000-02-29"));
        for bad in [
            "2026-02-29",
            "1900-02-29",
            "2026-00-10",
            "2026-13-01",
            "2026-04-31",
            "2026-12-00",
        ] {
            assert!(!is_valid_iso_date(bad), "must reject date: {bad}");
        }
    }

    #[test]
    fn json_escape_escapes_del_c1_bidi_and_unicode_tags() {
        let raw = "\x00\x7F\u{0085}\u{2028}\u{202E}\u{3164}\u{E0001}";
        assert_eq!(
            json_escape(raw),
            "\\u0000\\u007f\\u0085\\u2028\\u202e\\u3164\\udb40\\udc01"
        );
    }

    #[test]
    fn parse_source_date_epoch_rejects_signed_and_malformed() {
        assert_eq!(parse_source_date_epoch("0").as_deref(), Some("1970-01-01"));
        assert_eq!(parse_source_date_epoch("+100"), None);
        assert_eq!(parse_source_date_epoch("-1"), None);
        assert_eq!(parse_source_date_epoch("abc"), None);
    }
}
