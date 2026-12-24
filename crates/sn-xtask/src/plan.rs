//! Git-native backlog parser, Tarjan/DFS cycle checker, and `plan/README.md` generator.

use crate::collect_files_with_ext;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const META_MARKER: &str = "<!-- srx:plan:meta -->";
const MAX_PLAN_ITEM_BYTES: u64 = 512 * 1024;
const MAX_PLAN_README_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    {
        0x1_0000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        0x2_0000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

#[cfg(unix)]
const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(target_os = "linux")]
    {
        0x0800
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
}

fn reject_symlink_or_nonfile(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "path '{}' must be a regular non-symlink file",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("failed inspecting '{}': {e}", path.display())),
    }
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!(
            "path '{}' must be a regular non-symlink file",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
    }
    if fmeta.len() > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if (buf.len() as u64) > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("invalid UTF-8 in '{}': {e}", path.display()))
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("plan");
    let pid = std::process::id();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{fname}.tmp.{pid}.{seq}"));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("failed creating temp file '{}': {e}", tmp.display()))?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed writing temp file '{}': {e}", tmp.display()));
    }
    drop(file);

    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed replacing '{}': {e}", path.display()));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct PlanItem {
    pub key: String,
    pub kind: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub epic: String,
    pub milestone: String,
    pub depends_on: Vec<String>,
    pub satisfies_gates: Vec<String>,
    pub rel_path: String,
}

#[derive(Debug, Clone)]
pub struct PlanModel {
    pub epics: Vec<PlanItem>,
    pub tasks: Vec<PlanItem>,
}

pub fn load_plan(repo_root: &Path) -> Result<PlanModel, String> {
    let epic_files = collect_files_with_ext(&repo_root.join("plan/epics"), "md")?;
    let task_files = collect_files_with_ext(&repo_root.join("plan/tasks"), "md")?;

    let mut epics = Vec::new();
    let mut tasks = Vec::new();
    let mut seen_keys = BTreeSet::new();

    for path in epic_files {
        let rel = format!(
            "./epics/{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.md")
        );
        let text = read_regular_utf8_capped(&path, MAX_PLAN_ITEM_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
        let item = parse_item(&rel, &text, "epic")?;
        if !seen_keys.insert(item.key.clone()) {
            return Err(format!("Duplicate plan key '{}' in {rel}.", item.key));
        }
        epics.push(item);
    }
    for path in task_files {
        let rel = format!(
            "./tasks/{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.md")
        );
        let text = read_regular_utf8_capped(&path, MAX_PLAN_ITEM_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
        let item = parse_item(&rel, &text, "task")?;
        if !seen_keys.insert(item.key.clone()) {
            return Err(format!("Duplicate plan key '{}' in {rel}.", item.key));
        }
        tasks.push(item);
    }

    epics.sort_by(|a, b| a.key.cmp(&b.key));
    tasks.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.key.cmp(&b.key)));

    let model = PlanModel { epics, tasks };
    validate_model(&model)?;
    Ok(model)
}

pub fn validate_model(model: &PlanModel) -> Result<(), String> {
    let valid_statuses = [
        "backlog",
        "todo",
        "in_progress",
        "in_review",
        "blocked",
        "done",
        "cancelled",
    ];
    let epic_keys: BTreeSet<&str> = model.epics.iter().map(|e| e.key.as_str()).collect();
    let task_keys: BTreeSet<&str> = model.tasks.iter().map(|t| t.key.as_str()).collect();

    for e in &model.epics {
        if !valid_statuses.contains(&e.status.as_str()) {
            return Err(format!(
                "Epic '{}' has invalid status '{}'.",
                e.key, e.status
            ));
        }
    }
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for t in &model.tasks {
        if !valid_statuses.contains(&t.status.as_str()) {
            return Err(format!(
                "Task '{}' has invalid status '{}'.",
                t.key, t.status
            ));
        }
        if t.epic.is_empty() || !epic_keys.contains(t.epic.as_str()) {
            return Err(format!(
                "Task '{}' references unknown epic '{}'.",
                t.key, t.epic
            ));
        }
        let deps = adj.entry(t.key.as_str()).or_default();
        for dep in &t.depends_on {
            if !task_keys.contains(dep.as_str()) {
                return Err(format!("Task '{}' depends on unknown task '{dep}'.", t.key));
            }
            deps.push(dep.as_str());
        }
    }
    detect_cycles(&adj)
}

pub fn detect_cycles(adj: &BTreeMap<&str, Vec<&str>>) -> Result<(), String> {
    // Three-color DFS: 0 = unvisited, 1 = visiting, 2 = done.
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    let mut stack: Vec<&str> = Vec::new();
    for &node in adj.keys() {
        if state.get(node).copied().unwrap_or(0) == 0 {
            dfs_cycle(node, adj, &mut state, &mut stack)?;
        }
    }
    Ok(())
}

fn dfs_cycle<'a>(
    node: &'a str,
    adj: &BTreeMap<&'a str, Vec<&'a str>>,
    state: &mut BTreeMap<&'a str, u8>,
    stack: &mut Vec<&'a str>,
) -> Result<(), String> {
    state.insert(node, 1);
    stack.push(node);
    if let Some(neighbors) = adj.get(node) {
        for &next in neighbors {
            let st = state.get(next).copied().unwrap_or(0);
            if st == 1 {
                let start = stack.iter().position(|&n| n == next).unwrap_or(0);
                let mut cycle: Vec<&str> = stack[start..].to_vec();
                cycle.push(next);
                return Err(format!(
                    "Dependency cycle detected in plan/: {}",
                    cycle.join(" -> ")
                ));
            }
            if st == 0 {
                dfs_cycle(next, adj, state, stack)?;
            }
        }
    }
    stack.pop();
    state.insert(node, 2);
    Ok(())
}

pub fn render_readme(template: &str, model: &PlanModel) -> Result<String, String> {
    let summary = build_summary(model);
    let epics_tbl = build_epics_table(model);
    let dag = build_dag(model);
    let kanban = build_kanban_table(model);

    let out = replace_block(template, "summary", &summary)?;
    let out = replace_block(&out, "epics", &epics_tbl)?;
    let out = replace_block(&out, "dag", &dag)?;
    replace_block(&out, "kanban", &kanban)
}

pub fn sync(repo_root: &Path) -> Result<(), String> {
    let model = load_plan(repo_root)?;
    let readme_path = repo_root.join("plan/README.md");
    let current = read_regular_utf8_capped(&readme_path, MAX_PLAN_README_BYTES)
        .map_err(|e| format!("Failed reading plan/README.md: {e}"))?;
    let rendered = render_readme(&current, &model)?;
    write_atomic_nofollow(&readme_path, rendered.as_bytes())
        .map_err(|e| format!("Failed writing plan/README.md: {e}"))?;
    println!(
        "OK: plan sync updated plan/README.md ({} epics, {} tasks).",
        model.epics.len(),
        model.tasks.len()
    );
    Ok(())
}

pub fn check(repo_root: &Path) -> Result<(), String> {
    let plan_dir = repo_root.join("plan");
    if !is_real_dir(&plan_dir) {
        println!("SKIP: plan/ directory not present yet.");
        return Ok(());
    }
    let model = load_plan(repo_root)?;
    let readme_path = plan_dir.join("README.md");
    let current = read_regular_utf8_capped(&readme_path, MAX_PLAN_README_BYTES)
        .map_err(|e| format!("Failed reading plan/README.md: {e}"))?;
    let expected = render_readme(&current, &model)?;
    if current != expected {
        return Err("plan/README.md is out of sync. Run `cargo xtask plan sync`.".to_owned());
    }
    println!(
        "OK: plan check passed ({} epics, {} tasks, zero cycles).",
        model.epics.len(),
        model.tasks.len()
    );
    Ok(())
}

fn replace_block(text: &str, id: &str, body: &str) -> Result<String, String> {
    let start_tag = format!("<!-- srx:plan:start:{id} -->");
    let end_tag = format!("<!-- srx:plan:end:{id} -->");
    let Some(s_pos) = text.find(&start_tag) else {
        return Err(format!("plan/README.md missing marker '{start_tag}'."));
    };
    let after_start = s_pos + start_tag.len();
    let Some(rel_end) = text[after_start..].find(&end_tag) else {
        return Err(format!("plan/README.md missing marker '{end_tag}'."));
    };
    let e_pos = after_start + rel_end;
    let mut out = String::with_capacity(text.len() + body.len());
    out.push_str(&text[..after_start]);
    out.push('\n');
    out.push_str(body.trim_end());
    out.push('\n');
    out.push_str(&text[e_pos..]);
    Ok(out)
}

fn build_summary(model: &PlanModel) -> String {
    let count = |st: &str| model.tasks.iter().filter(|t| t.status == st).count();
    let done_keys: BTreeSet<&str> = model
        .tasks
        .iter()
        .filter(|t| t.status == "done")
        .map(|t| t.key.as_str())
        .collect();
    let next = model
        .tasks
        .iter()
        .find(|t| {
            (t.status == "todo" || t.status == "backlog")
                && t.depends_on.iter().all(|d| done_keys.contains(d.as_str()))
        })
        .map(|t| format!("`{}` ({})", t.key, t.title))
        .unwrap_or_else(|| "none".to_owned());

    format!(
        "* **Epics:** {} | **Tasks:** {} (`{}` done, `{}` in progress, `{}` in review, `{}` blocked, `{}` todo, `{}` backlog, `{}` cancelled)\n* **Next Ready Task:** {next}",
        model.epics.len(),
        model.tasks.len(),
        count("done"),
        count("in_progress"),
        count("in_review"),
        count("blocked"),
        count("todo"),
        count("backlog"),
        count("cancelled"),
    )
}

fn build_epics_table(model: &PlanModel) -> String {
    let mut s = String::from(
        "| Epic | Status | Priority | Milestone | Progress | Title |\n| :--- | :--- | :--- | :--- | :--- | :--- |\n",
    );
    for e in &model.epics {
        let total = model.tasks.iter().filter(|t| t.epic == e.key).count();
        let done = model
            .tasks
            .iter()
            .filter(|t| t.epic == e.key && t.status == "done")
            .count();
        s.push_str(&format!(
            "| [`{}`]({}) | `{}` | `{}` | `{}` | `{done}/{total}` | {} |\n",
            e.key, e.rel_path, e.status, e.priority, e.milestone, e.title
        ));
    }
    s
}

fn build_dag(model: &PlanModel) -> String {
    let mut s = String::from("```mermaid\nflowchart TD\n");
    for t in &model.tasks {
        let nid = format!("n_{}", t.key.replace('-', "_"));
        let tag = match t.status.as_str() {
            "done" => "DONE",
            "in_progress" => "WIP",
            "in_review" => "REV",
            "blocked" => "BLK",
            "todo" => "TODO",
            _ => "PLAN",
        };
        let label = t.title.replace('"', "'");
        let short: String = label.chars().take(54).collect();
        s.push_str(&format!("    {nid}[\"[{tag}] {short}\"]\n"));
    }
    for t in &model.tasks {
        let dst = format!("n_{}", t.key.replace('-', "_"));
        for dep in &t.depends_on {
            let src = format!("n_{}", dep.replace('-', "_"));
            s.push_str(&format!("    {src} --> {dst}\n"));
        }
    }
    s.push_str("```");
    s
}

fn build_kanban_table(model: &PlanModel) -> String {
    let mut s = String::from(
        "| Key | Status | Priority | Epic | Milestone | Gates | Depends On | Title |\n| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |\n",
    );
    for t in &model.tasks {
        let deps = if t.depends_on.is_empty() {
            "-".to_owned()
        } else {
            t.depends_on.join(", ")
        };
        let gates = if t.satisfies_gates.is_empty() {
            "-".to_owned()
        } else {
            t.satisfies_gates.join(", ")
        };
        s.push_str(&format!(
            "| [`{}`]({}) | `{}` | `{}` | `{}` | `{}` | {gates} | {deps} | {} |\n",
            t.key, t.rel_path, t.status, t.priority, t.epic, t.milestone, t.title
        ));
    }
    s
}

fn parse_item(rel: &str, text: &str, expected_kind: &str) -> Result<PlanItem, String> {
    let Some(marker_pos) = text.find(META_MARKER) else {
        return Err(format!("{rel}: missing '{META_MARKER}'."));
    };
    let rest = &text[marker_pos + META_MARKER.len()..];
    let Some(fence_start) = rest.find("```toml") else {
        return Err(format!("{rel}: missing fenced toml metadata block."));
    };
    let body = &rest[fence_start + 7..];
    let Some(fence_end) = body.find("```") else {
        return Err(format!("{rel}: unclosed toml metadata fence."));
    };
    let toml_text = &body[..fence_end];

    let mut kv: BTreeMap<String, String> = BTreeMap::new();
    let mut arrays: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut section = String::new();

    for line in toml_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            section = sec.trim().to_owned();
            continue;
        }
        let Some((raw_k, raw_v)) = trimmed.split_once('=') else {
            return Err(format!("{rel}: invalid metadata line '{trimmed}'."));
        };
        let key = if section.is_empty() {
            raw_k.trim().to_owned()
        } else {
            format!("{section}.{}", raw_k.trim())
        };
        let val = raw_v.trim();
        if val.starts_with('[') && val.ends_with(']') {
            let inner = &val[1..val.len() - 1];
            let items = if inner.trim().is_empty() {
                Vec::new()
            } else {
                inner
                    .split(',')
                    .map(|p| unquote(p.trim()))
                    .filter(|s| !s.is_empty())
                    .collect()
            };
            arrays.insert(key, items);
        } else {
            kv.insert(key, unquote(val));
        }
    }

    let get_req = |k: &str| -> Result<String, String> {
        kv.get(k)
            .cloned()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{rel}: missing required metadata field '{k}'."))
    };

    let kind = get_req("kind")?;
    if kind != expected_kind {
        return Err(format!(
            "{rel}: expected kind='{expected_kind}', got '{kind}'."
        ));
    }

    Ok(PlanItem {
        key: get_req("key")?,
        kind,
        title: get_req("title")?,
        status: get_req("status")?,
        priority: get_req("priority")?,
        epic: kv.get("epic").cloned().unwrap_or_default(),
        milestone: kv.get("ext.milestone").cloned().unwrap_or_default(),
        depends_on: arrays.get("depends_on").cloned().unwrap_or_default(),
        satisfies_gates: arrays
            .get("ext.satisfies_gates")
            .cloned()
            .unwrap_or_default(),
        rel_path: rel.to_owned(),
    })
}

fn unquote(raw: &str) -> String {
    if let Some(s) = raw.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        s.replace("\\\"", "\"")
    } else if let Some(s) = raw.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        s.to_owned()
    } else {
        raw.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "sn-xtask-plan-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(dir.join("plan/epics"));
        let _ = fs::create_dir_all(dir.join("plan/tasks"));
        dir
    }

    const README_TEMPLATE: &str = "\
<!-- srx:plan:start:summary -->
old
<!-- srx:plan:end:summary -->
<!-- srx:plan:start:epics -->
old
<!-- srx:plan:end:epics -->
<!-- srx:plan:start:dag -->
old
<!-- srx:plan:end:dag -->
<!-- srx:plan:start:kanban -->
old
<!-- srx:plan:end:kanban -->
";

    const SAMPLE_EPIC: &str = "\
<!-- srx:plan:meta -->
```toml
kind = \"epic\"
key = \"EP-1\"
title = \"Core\"
status = \"in_progress\"
priority = \"P0\"
```
";

    #[test]
    fn sync_and_check_roundtrip_and_oversize_rejection() {
        let dir = temp_dir("roundtrip");
        assert!(fs::write(dir.join("plan/README.md"), README_TEMPLATE).is_ok());
        assert!(fs::write(dir.join("plan/epics/ep1.md"), SAMPLE_EPIC).is_ok());

        assert!(sync(&dir).is_ok());
        assert!(check(&dir).is_ok());

        let big = format!(
            "{SAMPLE_EPIC}\n{}",
            "x".repeat((MAX_PLAN_ITEM_BYTES as usize) + 16)
        );
        assert!(fs::write(dir.join("plan/epics/ep1.md"), big).is_ok());
        let err = load_plan(&dir).err().unwrap_or_default();
        assert!(err.contains("exceeds"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_plan_readme() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("symlink");
        let real = dir.join("real.md");
        assert!(fs::write(&real, README_TEMPLATE).is_ok());
        assert!(fs::write(dir.join("plan/epics/ep1.md"), SAMPLE_EPIC).is_ok());
        assert!(symlink(&real, dir.join("plan/README.md")).is_ok());

        assert!(check(&dir).is_err());
        assert!(sync(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
