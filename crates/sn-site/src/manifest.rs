use crate::error::SiteError;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn reject_symlink_dir(dir: &Path) -> Result<(), SiteError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(SiteError::SecurityViolation(format!(
                    "directory '{}' must be a regular non-symlink directory",
                    dir.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(SiteError::Io(e)),
    }
}

fn reject_symlink_or_nonfile(path: &Path) -> Result<(), SiteError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(SiteError::SecurityViolation(format!(
                    "path '{}' must be a regular non-symlink file",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(SiteError::Io(e)),
    }
}

pub(crate) fn ensure_real_dir(dir: &Path) -> Result<(), SiteError> {
    reject_symlink_dir(dir)?;
    fs::create_dir_all(dir)?;
    reject_symlink_dir(dir)
}

pub(crate) fn write_regular_atomic(path: &Path, bytes: &[u8]) -> Result<(), SiteError> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    reject_symlink_dir(parent)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("site");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let mut file = opts.open(&tmp)?;
    let fmeta = match file.metadata() {
        Ok(m) => m,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(SiteError::Io(e));
        }
    };
    if !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(SiteError::SecurityViolation(format!(
            "temp file '{}' is not a regular file",
            tmp.display()
        )));
    }
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(SiteError::Io(e));
    }
    drop(file);
    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        SiteError::Io(e)
    })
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
    pub arcade_wasm_gzip_bytes: Option<usize>,
    pub arcade_boot_js_gzip_bytes: Option<usize>,
    pub flagship_wasm_gzip_bytes: Option<usize>,
    pub flagship_boot_js_gzip_bytes: Option<usize>,
    pub sn_modules: Vec<ModuleManifestEntry>,
}

impl BuildManifest {
    pub fn to_json_string(&self) -> String {
        let mut s = String::from("{\n");
        push_num(&mut s, "schema_version", 1, true);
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
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn resolve_git_sha(repo_root: &Path) -> String {
    if let Ok(sha) = env::var("SRX_GIT_SHA")
        && !sha.trim().is_empty()
    {
        return sha.trim().to_owned();
    }
    if let Ok(sha) = env::var("GITHUB_SHA")
        && !sha.trim().is_empty()
    {
        return sha.trim().to_owned();
    }
    if let Ok(output) = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo_root)
        .output()
        && output.status.success()
        && let Ok(text) = String::from_utf8(output.stdout)
    {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    "unknown".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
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
    fn build_manifest_emits_additive_pillar_keys_and_preserves_schema_v1() {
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
            arcade_wasm_gzip_bytes: None,
            arcade_boot_js_gzip_bytes: None,
            flagship_wasm_gzip_bytes: None,
            flagship_boot_js_gzip_bytes: None,
            sn_modules: Vec::new(),
        };
        let json = m.to_json_string();
        for needle in [
            "\"schema_version\": 1",
            "\"pillar\": \"shulni\"",
            "\"license\": \"Apache-2.0\"",
            "\"maturity\": \"pre_ga\"",
            "\"rss_path\": \"/rss.xml\"",
            "\"llms_path\": \"/llms.txt\"",
            "\"json_ld_enabled\": true",
            "\"cli_commands\": 25",
            "\"diagnostics\": 113",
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
}
