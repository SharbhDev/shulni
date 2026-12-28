use crate::compiler;
use crate::error::SiteError;
use crate::theme::{ShulniTheme, load_brand_asset_dims, parse_shulni_toml};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

const MAX_INGEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DIR_ENTRIES: usize = 4096;

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
}

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, SiteError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(SiteError::SecurityViolation(format!(
            "Path '{}' must be a regular non-symlink file.",
            path.display()
        )));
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
        return Err(SiteError::SecurityViolation(format!(
            "Path '{}' is not a regular file.",
            path.display()
        )));
    }
    if fmeta.len() > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "File '{}' exceeds {max_bytes} B read limit.",
            path.display()
        )));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "File '{}' exceeds {max_bytes} B read limit.",
            path.display()
        )));
    }
    String::from_utf8(buf).map_err(|e| {
        SiteError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid UTF-8 in '{}': {e}", path.display()),
        ))
    })
}

#[derive(Debug, Clone)]
pub struct GateEntry {
    pub id: String,
    pub wave: String,
    pub status: String,
    pub threshold: String,
    pub evidence: String,
}

#[derive(Debug, Clone)]
pub struct GateLedger {
    pub primary: Vec<GateEntry>,
    pub pqc: Vec<GateEntry>,
}

#[derive(Debug, Clone)]
pub struct ToolchainEntry {
    pub target: String,
    pub cc: String,
    pub version_min: String,
    pub flags: Vec<String>,
    pub sanitizers: Vec<String>,
    pub objdump: String,
    pub sha256: String,
    pub is_pinned: bool,
}

#[derive(Debug, Clone)]
pub struct G2Task {
    pub id: String,
    pub category: String,
    pub title: String,
    pub target_loc: u32,
    pub prompt_budget_tokens: u32,
    pub verifier: String,
}

#[derive(Debug, Clone)]
pub struct G2Model {
    pub id: String,
    pub tier: String,
    pub quant: String,
}

#[derive(Debug, Clone)]
pub struct G2Manifest {
    pub min_runs: u32,
    pub stdlib_index_max_tokens: u32,
    pub turn_prompt_max_tokens: u32,
    pub models: Vec<G2Model>,
    pub arms: Vec<String>,
    pub tasks: Vec<G2Task>,
}

#[derive(Debug, Clone)]
pub struct MessagingConfig {
    pub canonical_url: String,
    pub title: String,
    pub meta_description: String,
    pub github_description: String,
    pub hero_eyebrow: String,
    pub hero_h1: String,
    pub hero_lead: String,
    pub maturity: String,
    pub nav_maturity: String,
    pub backends: String,
    pub trinity_sharbh: String,
    pub trinity_shulni: String,
    pub trinity_prangri: String,
    pub trinity_mandrh: String,
}

const DEFAULT_MANDRH_BLURB: &str = "Mandrh isolates autonomous agents in hardware-verified compartments with a 12-op capability ABI, sealed Tier A/B fork_world(), zero-SSH hardened Linux UKI, and channel-bound attestation (ADR-0033).";

#[derive(Debug, Clone)]
pub struct CrateSummary {
    pub name: String,
    pub path: String,
    pub no_std: bool,
    pub license: String,
    pub modules: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct DocPage {
    pub slug: String,
    pub title: String,
    pub group: String,
    pub summary: String,
    pub rel_path: String,
    pub source_dir: String,
    pub body_md: String,
}

#[derive(Debug, Clone)]
pub struct WallpaperEntry {
    pub filename: String,
    pub device_kind: String,
    pub device_label: String,
    pub resolution: String,
    pub width: u32,
    pub height: u32,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefCmd {
    pub binary: String,
    pub subcommand: String,
    pub anchor: String,
    pub maturity: String,
    pub flags: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefCrate {
    pub name: String,
    pub zero_dep: bool,
    pub maturity: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefDiag {
    pub code: String,
    pub category: String,
    pub fix_kind: String,
    pub auto_fix: bool,
    pub maturity: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefEnv {
    pub name: String,
    pub maturity: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReferenceFacts {
    pub cmds: Vec<RefCmd>,
    pub crates: Vec<RefCrate>,
    pub diags: Vec<RefDiag>,
    pub envs: Vec<RefEnv>,
}

#[derive(Debug, Clone)]
pub struct SiteData {
    pub version: String,
    pub license: String,
    pub license_summary: String,
    pub messaging: MessagingConfig,
    pub changelog_md: String,
    pub theme: ShulniTheme,
    pub brand_dims: BTreeMap<String, (u32, u32)>,
    pub wallpapers: Vec<WallpaperEntry>,
    pub gates: GateLedger,
    pub toolchains: Vec<ToolchainEntry>,
    pub g2: G2Manifest,
    pub crates: Vec<CrateSummary>,
    pub docs: Vec<DocPage>,
    pub quickstart_md: Option<String>,
    pub troubleshooting_md: Option<String>,
    pub cookbook_check_md: Option<String>,
    pub cookbook_c11_md: Option<String>,
    pub cookbook_verify_md: Option<String>,
    pub cookbook_wasm_md: Option<String>,
    pub cookbook_pr_md: Option<String>,
    pub ref_facts: ReferenceFacts,
    pub katas: Vec<KataEntry>,
    pub stdlib_index_yaml: String,
    pub stdlib_index_tokens: usize,
    pub ebnf_grammar: String,
    pub ebnf_rule_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KataEntry {
    pub id: String,
    pub track: String,
    pub difficulty: String,
    pub verifier: String,
    pub entry_file: String,
    pub expected_fail_signature: String,
    pub title: String,
    pub summary: String,
    pub hint: String,
}

fn is_extended_invisible(c: char) -> bool {
    crate::is_bidi_or_invisible(c)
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

fn has_kata_forbidden_char(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || is_extended_invisible(c))
}

fn is_safe_repo_rel_path(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel
            .chars()
            .any(|c| c.is_control() || is_extended_invisible(c))
        && !Path::new(rel).components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
}

fn parse_katas_yaml(raw: &str) -> Result<Vec<KataEntry>, SiteError> {
    let mut katas: Vec<KataEntry> = Vec::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();
    let mut hints: BTreeMap<String, String> = BTreeMap::new();
    for (idx, line) in raw.lines().enumerate() {
        let lineno = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if has_kata_forbidden_char(trimmed) {
            return Err(SiteError::InvalidManifest(format!(
                "learn/katas.yaml:{lineno}: forbidden control or BiDi character."
            )));
        }
        if let Some(rest) = trimmed.strip_prefix("kata:") {
            let parts: Vec<&str> = rest.trim().split('|').collect();
            if parts.len() != 8 {
                return Err(SiteError::InvalidManifest(format!(
                    "learn/katas.yaml:{lineno}: expected 8 pipe fields in kata row."
                )));
            }
            let id = parts[0].trim();
            let entry_file = parts[4].trim();
            if id.is_empty() || !seen_ids.insert(id.to_owned()) {
                return Err(SiteError::InvalidManifest(format!(
                    "learn/katas.yaml:{lineno}: empty or duplicate kata id '{id}'."
                )));
            }
            if !is_safe_repo_rel_path(entry_file) {
                return Err(SiteError::SecurityViolation(format!(
                    "learn/katas.yaml:{lineno}: unsafe entry_file path '{entry_file}'."
                )));
            }
            katas.push(KataEntry {
                id: id.to_owned(),
                track: parts[1].trim().to_owned(),
                difficulty: parts[2].trim().to_owned(),
                verifier: parts[3].trim().to_owned(),
                entry_file: entry_file.to_owned(),
                expected_fail_signature: parts[5].trim().to_owned(),
                title: parts[6].trim().to_owned(),
                summary: parts[7].trim().to_owned(),
                hint: String::new(),
            });
        } else if let Some(rest) = trimmed.strip_prefix("hint:")
            && let Some((id, h)) = rest.trim().split_once('|')
        {
            hints.insert(id.trim().to_owned(), h.trim().to_owned());
        }
    }
    for k in &mut katas {
        if let Some(h) = hints.remove(&k.id) {
            k.hint = h;
        }
    }
    Ok(katas)
}

pub fn ingest_repo(repo_root: &Path) -> Result<SiteData, SiteError> {
    let version = read_regular_utf8_capped(&repo_root.join("VERSION"), MAX_INGEST_BYTES)?
        .trim()
        .to_owned();
    let narrative_path = repo_root.join("brand/narrative.yaml");
    let messaging_path = if is_real_file(&narrative_path) {
        narrative_path
    } else {
        repo_root.join("brand/messaging.yaml")
    };
    let messaging_raw = read_regular_utf8_capped(&messaging_path, MAX_INGEST_BYTES)?;
    let messaging = parse_messaging_yaml(&messaging_raw)?;
    let changelog_md = read_regular_utf8_capped(&repo_root.join("CHANGELOG.md"), MAX_INGEST_BYTES)?;
    let toml_raw = read_regular_utf8_capped(
        &repo_root.join("brand/themes/shulni.toml"),
        MAX_INGEST_BYTES,
    )?;
    let theme = parse_shulni_toml(&toml_raw)?;
    let brand_dims = load_brand_asset_dims(repo_root);
    let wallpapers = discover_wallpapers(repo_root);

    let gates_raw = read_regular_utf8_capped(&repo_root.join(".srx/gates.yaml"), MAX_INGEST_BYTES)?;
    let gates = parse_gates_yaml(&gates_raw)?;
    if gates.primary.len() != 18 || gates.pqc.len() != 7 {
        return Err(SiteError::InvalidManifest(format!(
            "gates.yaml expected 18 primary + 7 PQC sub-gates, got {} + {}.",
            gates.primary.len(),
            gates.pqc.len()
        )));
    }

    let tc_raw = read_regular_utf8_capped(
        &repo_root.join(".srx/c11-toolchains.yaml"),
        MAX_INGEST_BYTES,
    )?;
    let toolchains = parse_toolchains_yaml(&tc_raw)?;
    if toolchains.len() != 6 {
        return Err(SiteError::InvalidManifest(format!(
            "c11-toolchains.yaml expected 6 targets, got {}.",
            toolchains.len()
        )));
    }

    let tasks_raw =
        read_regular_utf8_capped(&repo_root.join("bench/llm/tasks.yaml"), MAX_INGEST_BYTES)?;
    let g2 = parse_g2_tasks_yaml(&tasks_raw)?;
    if g2.tasks.len() != 30 {
        return Err(SiteError::InvalidManifest(format!(
            "tasks.yaml expected 30 G2 tasks, got {}.",
            g2.tasks.len()
        )));
    }

    let guide_snapshot = compiler::fetch_guide_json(repo_root)?;
    let stdlib_index_yaml = guide_snapshot.stdlib_index_yaml;
    let stdlib_index_tokens = guide_snapshot.stdlib_index_tokens;
    let ebnf_grammar = guide_snapshot.ebnf_grammar;
    let ebnf_rule_count = guide_snapshot.ebnf_rule_count;

    let (license, crates) = collect_workspace_crates(repo_root)?;
    let license_exceptions: Vec<String> = crates
        .iter()
        .filter(|c| c.license != license)
        .map(|c| format!("{}: {}", c.name, c.license))
        .collect();
    let license_summary = if license_exceptions.is_empty() {
        format!("{license} License")
    } else {
        format!("{license} License ({})", license_exceptions.join(", "))
    };
    let docs = collect_docs(repo_root)?;
    let quickstart_path = repo_root.join("learn/quickstart.md");
    let quickstart_md = if is_real_file(&quickstart_path) {
        Some(read_regular_utf8_capped(
            &quickstart_path,
            MAX_INGEST_BYTES,
        )?)
    } else {
        None
    };
    let troubleshooting_path = repo_root.join("learn/troubleshooting.md");
    let troubleshooting_md = if is_real_file(&troubleshooting_path) {
        let raw = read_regular_utf8_capped(&troubleshooting_path, MAX_INGEST_BYTES)?;
        Some(strip_front_matter(&raw).to_owned())
    } else {
        None
    };
    let cookbook_check_path = repo_root.join("learn/cookbook-check.md");
    let cookbook_check_md = if is_real_file(&cookbook_check_path) {
        let raw = read_regular_utf8_capped(&cookbook_check_path, MAX_INGEST_BYTES)?;
        Some(strip_front_matter(&raw).to_owned())
    } else {
        None
    };
    let cookbook_c11_path = repo_root.join("learn/cookbook-c11.md");
    let cookbook_c11_md = if is_real_file(&cookbook_c11_path) {
        let raw = read_regular_utf8_capped(&cookbook_c11_path, MAX_INGEST_BYTES)?;
        Some(strip_front_matter(&raw).to_owned())
    } else {
        None
    };
    let cookbook_verify_path = repo_root.join("learn/cookbook-verify.md");
    let cookbook_verify_md = if is_real_file(&cookbook_verify_path) {
        let raw = read_regular_utf8_capped(&cookbook_verify_path, MAX_INGEST_BYTES)?;
        Some(strip_front_matter(&raw).to_owned())
    } else {
        None
    };
    let cookbook_wasm_path = repo_root.join("learn/cookbook-wasm.md");
    let cookbook_wasm_md = if is_real_file(&cookbook_wasm_path) {
        let raw = read_regular_utf8_capped(&cookbook_wasm_path, MAX_INGEST_BYTES)?;
        Some(strip_front_matter(&raw).to_owned())
    } else {
        None
    };
    let cookbook_pr_path = repo_root.join("learn/cookbook-pr.md");
    let cookbook_pr_md = if is_real_file(&cookbook_pr_path) {
        let raw = read_regular_utf8_capped(&cookbook_pr_path, MAX_INGEST_BYTES)?;
        Some(strip_front_matter(&raw).to_owned())
    } else {
        None
    };
    let facts_path = repo_root.join(".srx/reference-facts.yaml");
    let ref_facts = if is_real_file(&facts_path) {
        let raw = read_regular_utf8_capped(&facts_path, MAX_INGEST_BYTES)?;
        parse_reference_facts(&raw)?
    } else {
        ReferenceFacts::default()
    };
    let katas_path = repo_root.join("learn/katas.yaml");
    let katas = if is_real_file(&katas_path) {
        let raw = read_regular_utf8_capped(&katas_path, MAX_INGEST_BYTES)?;
        parse_katas_yaml(&raw)?
    } else {
        Vec::new()
    };

    Ok(SiteData {
        version,
        license,
        license_summary,
        messaging,
        changelog_md,
        theme,
        brand_dims,
        wallpapers,
        gates,
        toolchains,
        g2,
        crates,
        docs,
        quickstart_md,
        troubleshooting_md,
        cookbook_check_md,
        cookbook_c11_md,
        cookbook_verify_md,
        cookbook_wasm_md,
        cookbook_pr_md,
        ref_facts,
        katas,
        stdlib_index_yaml,
        stdlib_index_tokens,
        ebnf_grammar,
        ebnf_rule_count,
    })
}

fn strip_front_matter(md: &str) -> &str {
    let norm = md.strip_prefix('\u{feff}').unwrap_or(md);
    if !norm.starts_with("---\n") && !norm.starts_with("---\r\n") {
        return md;
    }
    let after_open = if norm.starts_with("---\r\n") { 5 } else { 4 };
    let rest = &norm[after_open..];
    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        offset += line.len();
        if trimmed == "---" {
            return &rest[offset..];
        }
    }
    md
}

fn reject_bad_control_or_bidi(raw: &str, field: &str) -> Result<(), SiteError> {
    if raw.chars().any(|c| {
        (c.is_control() && c != '\n' && c != '\t' && c != '\r') || is_extended_invisible(c)
    }) {
        return Err(SiteError::SecurityViolation(format!(
            "Disallowed control or BiDi character in reference-facts.yaml ({field})."
        )));
    }
    Ok(())
}

fn parse_reference_facts(raw: &str) -> Result<ReferenceFacts, SiteError> {
    reject_bad_control_or_bidi(raw, "manifest")?;
    let mut facts = ReferenceFacts::default();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("schema:")
            || trimmed.starts_with("repo:")
            || trimmed.starts_with("version:")
        {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("cmd: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 6 {
                return Err(SiteError::InvalidManifest(
                    "Invalid cmd record in .srx/reference-facts.yaml.".to_owned(),
                ));
            }
            facts.cmds.push(RefCmd {
                binary: parts[0].to_owned(),
                subcommand: parts[1].to_owned(),
                anchor: parts[2].to_owned(),
                maturity: parts[3].to_owned(),
                flags: parts[4].to_owned(),
                summary: parts[5].to_owned(),
            });
        } else if let Some(rest) = trimmed.strip_prefix("crate: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 4 {
                return Err(SiteError::InvalidManifest(
                    "Invalid crate record in .srx/reference-facts.yaml.".to_owned(),
                ));
            }
            facts.crates.push(RefCrate {
                name: parts[0].to_owned(),
                zero_dep: parts[1] == "true",
                maturity: parts[2].to_owned(),
                summary: parts[3].to_owned(),
            });
        } else if let Some(rest) = trimmed.strip_prefix("diag: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 6 {
                return Err(SiteError::InvalidManifest(
                    "Invalid diag record in .srx/reference-facts.yaml.".to_owned(),
                ));
            }
            facts.diags.push(RefDiag {
                code: parts[0].to_owned(),
                category: parts[1].to_owned(),
                fix_kind: parts[2].to_owned(),
                auto_fix: parts[3] == "true",
                maturity: parts[4].to_owned(),
                summary: parts[5].to_owned(),
            });
        } else if let Some(rest) = trimmed.strip_prefix("env: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 3 {
                return Err(SiteError::InvalidManifest(
                    "Invalid env record in .srx/reference-facts.yaml.".to_owned(),
                ));
            }
            facts.envs.push(RefEnv {
                name: parts[0].to_owned(),
                maturity: parts[1].to_owned(),
                summary: parts[2].to_owned(),
            });
        }
    }
    Ok(facts)
}

fn unquote_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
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
    } else if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn parse_messaging_yaml(text: &str) -> Result<MessagingConfig, SiteError> {
    let mut flat = BTreeMap::new();
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current_section: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = k.trim();
                let val = v.trim();
                if val.is_empty() {
                    current_section = Some(key.to_owned());
                    sections.entry(key.to_owned()).or_default();
                } else {
                    current_section = None;
                    flat.insert(key.to_owned(), unquote_value(val));
                }
            }
        } else if indent == 2
            && let Some(sec) = current_section.as_deref()
            && let Some((k, v)) = trimmed.split_once(':')
        {
            sections
                .entry(sec.to_owned())
                .or_default()
                .insert(k.trim().to_owned(), unquote_value(v));
        }
    }
    let get = |sec: &str, key: &str| {
        sections
            .get(sec)
            .and_then(|m| m.get(key))
            .filter(|v| !v.is_empty())
            .cloned()
    };
    let req = |candidates: &[Option<String>], label: &str| {
        candidates.iter().find_map(|c| c.clone()).ok_or_else(|| {
            SiteError::InvalidManifest(format!("brand/narrative.yaml missing '{label}'."))
        })
    };
    Ok(MessagingConfig {
        canonical_url: req(
            &[
                get("site", "canonical_url"),
                flat.get("canonical_url").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.canonical_url",
        )?,
        title: req(
            &[
                get("site", "title"),
                flat.get("title").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.title",
        )?,
        meta_description: req(
            &[
                get("site", "meta_description"),
                get("positioning", "tagline"),
                flat.get("meta_description")
                    .filter(|v| !v.is_empty())
                    .cloned(),
            ],
            "site.meta_description",
        )?,
        github_description: req(
            &[
                get("site", "github_description"),
                flat.get("github_description")
                    .filter(|v| !v.is_empty())
                    .cloned(),
            ],
            "site.github_description",
        )?,
        hero_eyebrow: req(
            &[
                get("site", "hero_eyebrow"),
                flat.get("hero_eyebrow").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.hero_eyebrow",
        )?,
        hero_h1: req(
            &[
                get("positioning", "headline"),
                flat.get("hero_h1").filter(|v| !v.is_empty()).cloned(),
            ],
            "positioning.headline",
        )?,
        hero_lead: req(
            &[
                get("positioning", "subhead"),
                flat.get("hero_lead").filter(|v| !v.is_empty()).cloned(),
            ],
            "positioning.subhead",
        )?,
        maturity: req(
            &[
                get("maturity", "label"),
                flat.get("maturity").filter(|v| !v.is_empty()).cloned(),
            ],
            "maturity.label",
        )?,
        nav_maturity: req(
            &[
                get("maturity", "nav_label"),
                flat.get("nav_maturity").filter(|v| !v.is_empty()).cloned(),
            ],
            "maturity.nav_label",
        )?,
        backends: req(
            &[
                get("site", "backends"),
                flat.get("backends").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.backends",
        )?,
        trinity_sharbh: req(&[get("trinity", "sharbh")], "trinity.sharbh")?,
        trinity_shulni: req(&[get("trinity", "shulni")], "trinity.shulni")?,
        trinity_prangri: req(&[get("trinity", "prangri")], "trinity.prangri")?,
        trinity_mandrh: get("trinity", "mandrh").unwrap_or_else(|| DEFAULT_MANDRH_BLURB.to_owned()),
    })
}

fn extract_quoted_items(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        out.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
}

fn collect_workspace_crates(repo_root: &Path) -> Result<(String, Vec<CrateSummary>), SiteError> {
    let root_text = read_regular_utf8_capped(&repo_root.join("Cargo.toml"), MAX_INGEST_BYTES)?;
    let mut section = String::new();
    let mut in_members = false;
    let mut members = Vec::new();
    let mut ws_license = String::new();

    for line in root_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            section = sec.trim().to_owned();
            in_members = false;
            continue;
        }
        if section == "workspace" && trimmed.starts_with("members") && trimmed.contains('[') {
            in_members = !trimmed.contains(']');
            extract_quoted_items(trimmed, &mut members);
            continue;
        }
        if in_members {
            extract_quoted_items(trimmed, &mut members);
            if trimmed.contains(']') {
                in_members = false;
            }
            continue;
        }
        if section == "workspace.package"
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == "license"
        {
            ws_license = unquote_value(v);
        }
    }
    if ws_license.is_empty() {
        return Err(SiteError::InvalidManifest(
            "Cargo.toml missing [workspace.package].license.".to_owned(),
        ));
    }

    let mut out = Vec::with_capacity(members.len());
    for rel in members {
        if !is_safe_repo_rel_path(&rel) {
            return Err(SiteError::SecurityViolation(format!(
                "Unsafe workspace member path '{rel}' in Cargo.toml."
            )));
        }
        let cargo_path = repo_root.join(&rel).join("Cargo.toml");
        if !is_real_file(&cargo_path) {
            continue;
        }
        let text = read_regular_utf8_capped(&cargo_path, MAX_INGEST_BYTES)?;
        let mut pkg_sec = String::new();
        let mut name = String::new();
        let mut license = ws_license.clone();
        let mut summary = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(sec) = trimmed.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                pkg_sec = sec.trim().to_owned();
                continue;
            }
            if pkg_sec == "package"
                && let Some((k, v)) = trimmed.split_once('=')
            {
                match k.trim() {
                    "name" => name = unquote_value(v),
                    "license" => license = unquote_value(v),
                    "description" => summary = unquote_value(v),
                    _ => {}
                }
            }
        }
        if name.is_empty() {
            name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
        }
        let lib_path = repo_root.join(&rel).join("src/lib.rs");
        let no_std = read_regular_utf8_capped(&lib_path, MAX_INGEST_BYTES)
            .map(|src| src.lines().take(20).any(|l| l.contains("#![no_std]")))
            .unwrap_or(false);
        let src_dir = repo_root.join(&rel).join("src");
        let mut modules = Vec::new();
        if is_real_dir(&src_dir) {
            let mut entries = Vec::new();
            for entry in fs::read_dir(&src_dir)? {
                if entries.len() >= MAX_DIR_ENTRIES {
                    return Err(SiteError::BudgetExceeded(format!(
                        "Source directory '{}' exceeds {MAX_DIR_ENTRIES} entry cap.",
                        src_dir.display()
                    )));
                }
                if let Ok(e) = entry {
                    entries.push(e);
                }
            }
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let p = e.path();
                if is_real_file(&p)
                    && p.extension().and_then(|x| x.to_str()) == Some("rs")
                    && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                    && stem != "lib"
                    && stem != "main"
                {
                    modules.push(stem.to_owned());
                }
            }
        }
        out.push(CrateSummary {
            name,
            path: rel,
            no_std,
            license,
            modules,
            summary,
        });
    }
    Ok((ws_license, out))
}

fn collect_docs(repo_root: &Path) -> Result<Vec<DocPage>, SiteError> {
    let entries: &[(&str, &str, &str, &str, &str)] = &[
        (
            "readme",
            "Shulni Overview (README)",
            "Overview",
            "Repository layout, design pillars, and Trika iconography.",
            "README.md",
        ),
        (
            "design/shulni",
            "Language & Compiler Architecture",
            "Design",
            "3-Stratum memory model, Backend Tier 1/2/3 ladder, Prangri and Sharbh hosting.",
            "design/shulni.md",
        ),
        (
            "design/vision",
            "Shulni Vision, SWOT & Strategy",
            "Strategy",
            "MultiPL-E counter-strategy, SWOT, Porter, TCO, JTBD, STRIDE, FMEA, and TRIZ.",
            "design/vision.md",
        ),
        (
            "design/roadmap",
            "Release Roadmap (v0.1 to v1.0)",
            "Roadmap",
            "Dual-gate SemVer milestones, honest v0.0.1 compiler audit, and G0-G17 crosswalk.",
            "design/roadmap.md",
        ),
        (
            "design/gtm",
            "Go-To-Market (GTM) Strategy",
            "Strategy",
            "4-phase adoption ladder, C11 leaf drop-in wedge, KPIs, and pivot triggers.",
            "design/gtm.md",
        ),
        (
            "design/landscape",
            "Competitive Language Landscape",
            "Landscape",
            "16-language matrix, category SWOT, and cross-category STRIDE takeaways.",
            "design/landscape.md",
        ),
        (
            "design/workflows",
            "Agentic Compiler Workflows",
            "Workflows",
            "Worktree rules, .agents doors, 3-OS C11 matrix, and ABI lockstep checks.",
            "design/workflows.md",
        ),
        (
            "design/journeys",
            "User & Agent Journeys",
            "Design",
            "Five end-to-end journeys across Prangri, Sharbh, RP2350, C11 leaves, and local agents.",
            "design/journeys.md",
        ),
        (
            "design/portal",
            "Static Portal Architecture",
            "Design",
            "Dual-target sn-site architecture, zero-JS CSP, and sn-arcade WASM airlock.",
            "design/portal.md",
        ),
        (
            "design/settings",
            "Configuration & Policy Contract",
            "Design",
            "Tighten-only precedence, .srx policy files, env vars, and declarative sn.toml schema.",
            "design/settings.md",
        ),
        (
            "design/brand",
            "Brand & Palette Engineering",
            "Brand",
            "OKLCH lightness, WCAG 2.2 / CVD floors, RGB565, and DRM_FORMAT_C8 quantization.",
            "design/brand.md",
        ),
        (
            "features/matrix",
            "Feature-to-Gate Matrix",
            "Features",
            "Traceability matrix mapping Shulni features to crates, milestones, and gates.",
            "features/matrix.md",
        ),
        (
            "features/wishlist",
            "Feature Wishlist & Refusals",
            "Features",
            "Candidate v0.2-v1.0 enhancements paired with permanent anti-feature refusals.",
            "features/wishlist.md",
        ),
        (
            "learn/intern",
            "Intern Onboarding Guide",
            "Learn",
            "Repository layout, fork or portable worktree setup, hooks, and DCO commits.",
            "learn/intern.md",
        ),
        (
            "learn/developer",
            "Developer Handbook",
            "Learn",
            "Daily compiler pipeline, 3-Stratum rules, C11 conformance, and Miri workflow.",
            "learn/developer.md",
        ),
        (
            "learn/architect",
            "Systems Architect Guide",
            "Learn",
            "ModuleSeam, FoundationBridge, Backend Tier 1/2/3, and SN-INV-01 boundaries.",
            "learn/architect.md",
        ),
        (
            "learn/manager",
            "Engineering Manager Guide",
            "Learn",
            "Dual-gate governance, plan DAG, DEFERRED.md, GTM KPIs, and Apache-2.0 policy.",
            "learn/manager.md",
        ),
        (
            "scripts/readme",
            "Pure-Rust Packaging Policy",
            "Operations",
            "Zero-shell automation policy, sn-xtask ownership, and signed release artifacts.",
            "scripts/README.md",
        ),
        (
            "principles/index",
            "Core Principles (SN-P01 to SN-P12)",
            "Constitution",
            "12 normative language principles across 4 precedence ranks.",
            "principles/README.md",
        ),
        (
            "plan/index",
            "Git-Native Feature Backlog & DAG",
            "Backlog",
            "Epics, tasks, dependency DAG, and satisfies_gates crosswalk.",
            "plan/README.md",
        ),
        (
            "features/freeze",
            "Feature Freeze & Refused Anti-Features",
            "Features",
            "Frozen contract items SN-FF-001 to SN-FF-032 and refused SN-AF items.",
            "features/freeze.md",
        ),
        (
            "brand/design",
            "Visual Design System & Dual Register",
            "Brand",
            "Mythic Emblem and Editorial UI registers, 20 SyntaxTokens, CVD, and G13 rules.",
            "brand/DESIGN.md",
        ),
        (
            "brand/iconography",
            "Canonical Iconography Specification",
            "Brand",
            "Classical Ugra-Shulini canon, asset suite, hard prohibitions, and CLI markers.",
            "brand/ICONOGRAPHY.md",
        ),
        (
            "brand/voice",
            "Verbal Identity Kit",
            "Brand",
            "Locked taglines, phonetics, character-bounded bios, and Apache-2.0 copy guardrails.",
            "brand/VOICE.md",
        ),
        (
            "dossiers/index",
            "Peer Language Dossier Catalog (24)",
            "Landscape",
            "Index of 24 live-verified agentic and systems/effect peer-language dossiers.",
            "dossiers/README.md",
        ),
        (
            "research/index",
            "Verified Literature Corpus",
            "Research",
            "37 verified T1-T5 academic and standards records backing SN-P01 to SN-P12.",
            "research/README.md",
        ),
        (
            "deferred",
            "Deferred Enforcement Register",
            "Governance",
            "Shrink-only ledger tracking live v0.0.1 spec-to-compiler gaps.",
            "DEFERRED.md",
        ),
        (
            "specs/sn",
            "Compiler & SSA IR Spec (srx-sn)",
            "Specification",
            "Grammar subset, typed SSA IR, strict ISO C11 lowering, and edit-CAS protocol.",
            "specs/sn.md",
        ),
        (
            "adr/0001-stage1-c11",
            "ADR-0001: Stage 1 ISO C11 Backend",
            "ADR",
            "Stage 1 strict ISO C11 backend, Wave 0-4 gates, and SN-INV-01 crypto exclusion.",
            "adr/0001-stage1-c11.md",
        ),
        (
            "agents",
            "Workspace Rules (AGENTS.md)",
            "Governance",
            "Clean-room posture, ASD-STE100 standard, and signed commit rules.",
            "AGENTS.md",
        ),
        (
            "contributing",
            "Contributing Guide",
            "Governance",
            "Contribution workflow, commit signing, and verification checks.",
            "CONTRIBUTING.md",
        ),
        (
            "security",
            "Security Policy",
            "Governance",
            "Vulnerability disclosure process and cryptographic boundary.",
            "SECURITY.md",
        ),
        (
            "changelog",
            "Changelog",
            "Releases",
            "SemVer release and scaffold history starting from 0.0.1.",
            "CHANGELOG.md",
        ),
    ];

    let mut out = Vec::with_capacity(entries.len());
    let mut seen_paths = BTreeSet::new();
    let mut seen_slugs = BTreeSet::new();
    for &(slug, title, group, summary, rel_path) in entries {
        let body_md = read_regular_utf8_capped(&repo_root.join(rel_path), MAX_INGEST_BYTES)?;
        let source_dir = Path::new(rel_path)
            .parent()
            .and_then(Path::to_str)
            .unwrap_or("")
            .to_owned();
        seen_paths.insert(rel_path.to_owned());
        seen_slugs.insert(slug.to_owned());
        out.push(DocPage {
            slug: slug.to_owned(),
            title: title.to_owned(),
            group: group.to_owned(),
            summary: summary.to_owned(),
            rel_path: rel_path.to_owned(),
            source_dir,
            body_md,
        });
    }

    let auto_dirs: &[(&str, &str, bool)] = &[
        ("design", "Design", false),
        ("specs", "Specification", false),
        ("adr", "ADR", true),
        ("principles", "Constitution", false),
        ("features", "Features", false),
        ("dossiers", "Landscape", false),
        ("research", "Research", false),
        ("learn", "Learn", false),
        ("plan/epics", "Backlog", false),
        ("plan/tasks", "Backlog", false),
    ];
    for &(subdir, group, only_numbered) in auto_dirs {
        let dir = repo_root.join(subdir);
        if !is_real_dir(&dir) {
            continue;
        }
        let mut dir_entries = Vec::new();
        for entry in fs::read_dir(&dir)? {
            if dir_entries.len() >= MAX_DIR_ENTRIES {
                return Err(SiteError::BudgetExceeded(format!(
                    "Doc directory '{}' exceeds {MAX_DIR_ENTRIES} entry cap.",
                    dir.display()
                )));
            }
            dir_entries.push(entry?);
        }
        dir_entries.sort_by_key(|e| e.file_name());
        for entry in dir_entries {
            let path = entry.path();
            if subdir == "dossiers" && is_real_dir(&path) {
                let slug_name = entry.file_name().to_string_lossy().into_owned();
                let readme = path.join("README.md");
                if !is_real_file(&readme) {
                    continue;
                }
                let rel_path = format!("dossiers/{slug_name}/README.md");
                let slug = format!("dossiers/{slug_name}");
                if seen_paths.contains(&rel_path) || seen_slugs.contains(&slug) {
                    continue;
                }
                let body_md = read_regular_utf8_capped(&readme, MAX_INGEST_BYTES)?;
                let (title, summary) = extract_md_title_and_summary(&body_md, &slug_name);
                seen_paths.insert(rel_path.clone());
                seen_slugs.insert(slug.clone());
                out.push(DocPage {
                    slug,
                    title,
                    group: group.to_owned(),
                    summary,
                    rel_path,
                    source_dir: format!("dossiers/{slug_name}"),
                    body_md,
                });
                continue;
            }
            if !is_real_file(&path) {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if !file_name.ends_with(".md") || file_name == "README.md" {
                continue;
            }
            if only_numbered && !file_name.starts_with('0') {
                continue;
            }
            let stem = file_name.trim_end_matches(".md");
            let rel_path = format!("{subdir}/{file_name}");
            let slug = format!("{subdir}/{stem}");
            if seen_paths.contains(&rel_path) || seen_slugs.contains(&slug) {
                continue;
            }
            let raw_md = read_regular_utf8_capped(&path, MAX_INGEST_BYTES)?;
            let body_md = strip_front_matter(&raw_md).to_owned();
            let (title, summary) = extract_md_title_and_summary(&body_md, stem);
            seen_paths.insert(rel_path.clone());
            seen_slugs.insert(slug.clone());
            out.push(DocPage {
                slug,
                title,
                group: group.to_owned(),
                summary,
                rel_path,
                source_dir: subdir.to_owned(),
                body_md,
            });
        }
    }
    Ok(out)
}

fn extract_md_title_and_summary(md: &str, fallback_slug: &str) -> (String, String) {
    let mut title = String::new();
    let mut summary = String::new();
    let mut in_fence = false;
    for raw in md.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if title.is_empty()
            && let Some(h) = trimmed.strip_prefix("# ")
        {
            title = h
                .trim()
                .replace('`', "")
                .replace("**", "")
                .trim()
                .to_owned();
            continue;
        }
        if !title.is_empty()
            && summary.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('*')
            && !trimmed.starts_with('-')
            && !trimmed.starts_with('|')
            && !trimmed.starts_with('>')
            && !trimmed.starts_with('<')
        {
            let clean = trimmed.replace('`', "").replace("**", "").replace('*', "");
            let mut chars = clean.chars();
            let take: String = chars.by_ref().take(160).collect();
            summary = if chars.next().is_some() {
                format!("{}…", take.trim_end())
            } else {
                take
            };
            break;
        }
    }
    if title.is_empty() {
        title = fallback_slug.replace(['-', '_'], " ");
    }
    if summary.is_empty() {
        summary = format!("Repository documentation for {fallback_slug}.");
    }
    (title, summary)
}

fn unquote_yaml(s: &str) -> String {
    let t = s.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        return inner.replace("\\\"", "\"");
    }
    if let Some(inner) = t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        return inner.to_owned();
    }
    t.to_owned()
}

fn parse_yaml_list(raw: &str) -> Vec<String> {
    let t = raw.trim();
    let Some(inner) = t.strip_prefix('[').and_then(|x| x.strip_suffix(']')) else {
        return Vec::new();
    };
    if inner.trim().is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    for ch in inner.chars() {
        if ch == '"' {
            in_quote = !in_quote;
            cur.push(ch);
        } else if ch == ',' && !in_quote {
            out.push(unquote_yaml(&cur));
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        out.push(unquote_yaml(&cur));
    }
    out
}

pub fn parse_gates_yaml(raw: &str) -> Result<GateLedger, SiteError> {
    let mut primary = Vec::new();
    let mut pqc = Vec::new();
    let mut section = "";
    let mut cur: Option<GateEntry> = None;

    let flush =
        |sec: &str, item: Option<GateEntry>, pri: &mut Vec<GateEntry>, sub: &mut Vec<GateEntry>| {
            if let Some(g) = item {
                if sec == "pqc_subgates" {
                    sub.push(g);
                } else {
                    pri.push(g);
                }
            }
        };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "gates:" {
            flush(section, cur.take(), &mut primary, &mut pqc);
            section = "gates";
            continue;
        }
        if trimmed == "pqc_subgates:" {
            flush(section, cur.take(), &mut primary, &mut pqc);
            section = "pqc_subgates";
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- id:") {
            flush(section, cur.take(), &mut primary, &mut pqc);
            cur = Some(GateEntry {
                id: unquote_yaml(rest),
                wave: String::new(),
                status: String::new(),
                threshold: String::new(),
                evidence: String::new(),
            });
            continue;
        }
        if let Some(ref mut g) = cur
            && let Some((k, v)) = trimmed.split_once(':')
        {
            match k.trim() {
                "wave" => g.wave = unquote_yaml(v),
                "status" => g.status = unquote_yaml(v),
                "threshold" => g.threshold = unquote_yaml(v),
                "evidence" => g.evidence = unquote_yaml(v),
                _ => {}
            }
        }
    }
    flush(section, cur.take(), &mut primary, &mut pqc);
    Ok(GateLedger { primary, pqc })
}

pub fn parse_toolchains_yaml(raw: &str) -> Result<Vec<ToolchainEntry>, SiteError> {
    let mut out = Vec::new();
    let mut cur: Option<ToolchainEntry> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- target:") {
            if let Some(tc) = cur.take() {
                out.push(tc);
            }
            cur = Some(ToolchainEntry {
                target: unquote_yaml(rest),
                cc: String::new(),
                version_min: String::new(),
                flags: Vec::new(),
                sanitizers: Vec::new(),
                objdump: String::new(),
                sha256: String::new(),
                is_pinned: false,
            });
            continue;
        }
        if let Some(ref mut tc) = cur
            && let Some((k, v)) = trimmed.split_once(':')
        {
            match k.trim() {
                "cc" => tc.cc = unquote_yaml(v),
                "version_min" => tc.version_min = unquote_yaml(v),
                "flags" => tc.flags = parse_yaml_list(v),
                "sanitizers" => tc.sanitizers = parse_yaml_list(v),
                "objdump" => tc.objdump = unquote_yaml(v),
                "sha256" => {
                    let digest = unquote_yaml(v);
                    tc.is_pinned = digest != "unpinned-host-dev" && !digest.is_empty();
                    tc.sha256 = digest;
                }
                _ => {}
            }
        }
    }
    if let Some(tc) = cur.take() {
        out.push(tc);
    }
    Ok(out)
}

pub fn parse_g2_tasks_yaml(raw: &str) -> Result<G2Manifest, SiteError> {
    let mut min_runs = 3u32;
    let mut stdlib_index_max_tokens = 2000u32;
    let mut turn_prompt_max_tokens = 4000u32;
    let mut models = Vec::new();
    let mut arms = Vec::new();
    let mut tasks = Vec::new();
    let mut section = "";
    let mut cur_model: Option<G2Model> = None;
    let mut cur_task: Option<G2Task> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "models:" {
            section = "models";
            continue;
        }
        if trimmed == "arms:" {
            if let Some(m) = cur_model.take() {
                models.push(m);
            }
            section = "arms";
            continue;
        }
        if trimmed == "tasks:" {
            section = "tasks";
            continue;
        }
        match section {
            "" => {
                if let Some((k, v)) = trimmed.split_once(':') {
                    match k.trim() {
                        "min_runs" => min_runs = v.trim().parse().unwrap_or(3),
                        "stdlib_index_max_tokens" => {
                            stdlib_index_max_tokens = v.trim().parse().unwrap_or(2000);
                        }
                        "turn_prompt_max_tokens" => {
                            turn_prompt_max_tokens = v.trim().parse().unwrap_or(4000);
                        }
                        _ => {}
                    }
                }
            }
            "models" => {
                if let Some(rest) = trimmed.strip_prefix("- id:") {
                    if let Some(m) = cur_model.take() {
                        models.push(m);
                    }
                    cur_model = Some(G2Model {
                        id: unquote_yaml(rest),
                        tier: String::new(),
                        quant: String::new(),
                    });
                } else if let Some(ref mut m) = cur_model
                    && let Some((k, v)) = trimmed.split_once(':')
                {
                    match k.trim() {
                        "tier" => m.tier = unquote_yaml(v),
                        "quant" => m.quant = unquote_yaml(v),
                        _ => {}
                    }
                }
            }
            "arms" => {
                if let Some(rest) = trimmed.strip_prefix("- ") {
                    arms.push(unquote_yaml(rest));
                }
            }
            "tasks" => {
                if let Some(rest) = trimmed.strip_prefix("- id:") {
                    if let Some(t) = cur_task.take() {
                        tasks.push(t);
                    }
                    cur_task = Some(G2Task {
                        id: unquote_yaml(rest),
                        category: String::new(),
                        title: String::new(),
                        target_loc: 0,
                        prompt_budget_tokens: 0,
                        verifier: String::new(),
                    });
                } else if let Some(ref mut t) = cur_task
                    && let Some((k, v)) = trimmed.split_once(':')
                {
                    match k.trim() {
                        "category" => t.category = unquote_yaml(v),
                        "title" => t.title = unquote_yaml(v),
                        "target_loc" => t.target_loc = v.trim().parse().unwrap_or(0),
                        "prompt_budget_tokens" => {
                            t.prompt_budget_tokens = v.trim().parse().unwrap_or(0);
                        }
                        "verifier" => t.verifier = unquote_yaml(v),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(m) = cur_model.take() {
        models.push(m);
    }
    if let Some(t) = cur_task.take() {
        tasks.push(t);
    }

    Ok(G2Manifest {
        min_runs,
        stdlib_index_max_tokens,
        turn_prompt_max_tokens,
        models,
        arms,
        tasks,
    })
}

fn discover_wallpapers(repo_root: &Path) -> Vec<WallpaperEntry> {
    let dir = repo_root.join("brand/wallpapers");
    if !is_real_dir(&dir) {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in rd.take(MAX_DIR_ENTRIES).filter_map(Result::ok) {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let path = entry.path();
        let ext_ok = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp"
            )
        });
        if !ext_ok {
            continue;
        }
        let Some(filename) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        entries.push(parse_wallpaper_entry(filename));
    }
    entries.sort_by(|a, b| {
        wallpaper_device_rank(&a.device_kind)
            .cmp(&wallpaper_device_rank(&b.device_kind))
            .then_with(|| a.filename.cmp(&b.filename))
    });
    entries
}

fn wallpaper_device_rank(kind: &str) -> u8 {
    match kind {
        "desktop" => 0,
        "ultrawide" => 1,
        "mobile" => 2,
        _ => 3,
    }
}

fn parse_wallpaper_entry(filename: String) -> WallpaperEntry {
    let stem = filename
        .rsplit_once('.')
        .map_or(filename.as_str(), |(s, _)| s);
    let parts: Vec<&str> = stem.split('-').collect();
    let (device_kind, device_label, body_start) = match parts.first().copied() {
        Some("desktop") => ("desktop", "Desktop (16:9)", 1),
        Some("ultrawide") => ("ultrawide", "Ultrawide (21:9)", 1),
        Some("mobile") => ("mobile", "Mobile (9:19.5)", 1),
        _ => ("other", "Wallpaper", 0),
    };
    let (width, height, resolution, body_end) = if let Some(last) = parts.last().copied()
        && let Some((ws, hs)) = last.split_once('x')
        && let (Ok(w), Ok(h)) = (ws.parse::<u32>(), hs.parse::<u32>())
        && w > 0
        && h > 0
    {
        (w, h, format!("{w}×{h}"), parts.len().saturating_sub(1))
    } else {
        (2560, 1440, "Custom".to_owned(), parts.len())
    };
    let middle = if body_start < body_end {
        parts[body_start..body_end].join("-")
    } else {
        stem.to_owned()
    };
    let label = match middle.as_str() {
        "trinity" => "Converging Trika".to_owned(),
        "sharbh" => "Harmonized Sharbh Hero".to_owned(),
        "shulni" => "Shulni Rising Hero".to_owned(),
        "prangri" => "Prangri Descending Hero".to_owned(),
        other => other
            .split('-')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut chars = w.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    };
    WallpaperEntry {
        filename,
        device_kind: device_kind.to_owned(),
        device_label: device_label.to_owned(),
        resolution,
        width,
        height,
        label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn read_regular_utf8_capped_enforces_limit_and_rejects_symlinks() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-ingest-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let file = dir.join("manifest.yaml");
        assert!(fs::write(&file, "version: 1\n").is_ok());
        assert_eq!(
            read_regular_utf8_capped(&file, 64).ok().as_deref(),
            Some("version: 1\n")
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
    fn parse_narrative_and_legacy_messaging_yaml() {
        let nested = r#"schema_version: 1
owner: "brand/narrative.yaml"
standard: "ASD-STE100 Issue 9"
site:
  canonical_url: "https://shulni.dev"
  title: "Shulni"
  github_description: "GH."
  hero_eyebrow: "EYEBROW"
  backends: "ISO C11"
positioning:
  headline: "Explicit code."
  tagline: "Tagline fallback."
  subhead: "Lead."
maturity:
  stage: "pre_ga"
  label: "Language Preview"
  nav_label: "Preview"
trinity:
  sharbh: "S"
  shulni: "L"
  prangri: "P"
"#;
        let parsed = parse_messaging_yaml(nested);
        assert!(matches!(
            parsed,
            Ok(ref m)
                if m.meta_description == "Tagline fallback."
                    && m.hero_h1 == "Explicit code."
                    && m.maturity == "Language Preview"
                    && m.trinity_prangri == "P"
        ));

        let legacy = r#"canonical_url: "https://shulni.dev"
title: "Shulni"
meta_description: "Meta."
github_description: "GH."
hero_eyebrow: "EYEBROW"
hero_h1: "Headline."
hero_lead: "Lead."
maturity: "Language Preview"
nav_maturity: "Preview"
backends: "ISO C11"
trinity:
  sharbh: "S"
  shulni: "L"
  prangri: "P"
"#;
        let parsed_legacy = parse_messaging_yaml(legacy);
        assert!(matches!(
            parsed_legacy,
            Ok(ref m) if m.hero_h1 == "Headline." && m.trinity_sharbh == "S"
        ));

        assert!(parse_messaging_yaml("trinity:\n  sharbh: \"S\"\n").is_err());
    }

    #[test]
    fn unquote_and_ingest_parsers_block_invisible_duplicate_and_traversal() {
        assert_eq!(unquote_value(r#""a\\""#), r#"a\"#);
        assert_eq!(unquote_value(r#""a\"b\\c""#), r#"a"b\c"#);

        assert!(parse_katas_yaml("kata: k1|t|d|v|katas/a.sn|sig|title|sum\u{200B}\n").is_err());
        assert!(parse_katas_yaml("kata: k1|t|d|v|katas/a.sn|sig|title|sum\u{3164}\n").is_err());
        assert!(parse_katas_yaml("kata: |t|d|v|katas/a.sn|sig|title|sum\n").is_err());
        assert!(
            parse_katas_yaml(
                "kata: k1|t|d|v|katas/a.sn|sig|title|sum\nkata: k1|t|d|v|katas/b.sn|sig|title|sum\n"
            )
            .is_err()
        );
        assert!(parse_katas_yaml("kata: k1|t|d|v|../secret.sn|sig|title|sum\n").is_err());
        assert!(parse_katas_yaml("kata: k1|t|d|v|/etc/passwd|sig|title|sum\n").is_err());
        assert!(parse_katas_yaml("kata: k1|t|d|v|katas/a.sn|sig|title|sum\n").is_ok());

        assert!(parse_reference_facts("cmd: a|b|c|d|e|f\u{200B}\n").is_err());
        assert!(parse_reference_facts("cmd: a|b|c|d|e|f\u{3164}\n").is_err());
        assert!(!is_safe_repo_rel_path("../other"));
        assert!(!is_safe_repo_rel_path("/abs/crate"));
        assert!(!is_safe_repo_rel_path("crates\\sn-base"));
        assert!(is_safe_repo_rel_path("crates/sn-base"));
    }
}
