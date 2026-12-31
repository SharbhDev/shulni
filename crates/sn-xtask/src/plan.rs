//! Git-native backlog parser, Tarjan/DFS cycle checker, and `plan/README.md` generator.

use crate::{
    collect_files_with_ext, read_regular_utf8_capped, reject_symlink_ancestors,
    write_atomic_nofollow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const META_MARKER: &str = "<!-- srx:plan:meta -->";
const MAX_PLAN_ITEM_BYTES: u64 = 512 * 1024;
const MAX_PLAN_README_BYTES: u64 = 4 * 1024 * 1024;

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

fn is_valid_plan_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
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
        if !is_valid_plan_key(&e.key) {
            return Err(format!("Epic key '{}' contains invalid characters.", e.key));
        }
        if !valid_statuses.contains(&e.status.as_str()) {
            return Err(format!(
                "Epic '{}' has invalid status '{}'.",
                e.key, e.status
            ));
        }
    }
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for t in &model.tasks {
        if !is_valid_plan_key(&t.key) {
            return Err(format!("Task key '{}' contains invalid characters.", t.key));
        }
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
    detect_cycles(&adj)?;
    for epic in &model.epics {
        validate_epic_status(epic, &model.tasks)?;
    }
    Ok(())
}

fn validate_epic_status(epic: &PlanItem, tasks: &[PlanItem]) -> Result<(), String> {
    let tasks: Vec<_> = tasks
        .iter()
        .filter(|task| task.epic == epic.key)
        .map(|task| task.status.as_str())
        .collect();
    if tasks.is_empty() {
        return Ok(());
    }
    let consistent = if tasks.iter().all(|&status| status == "cancelled") {
        epic.status == "cancelled"
    } else if tasks
        .iter()
        .all(|&status| matches!(status, "done" | "cancelled"))
    {
        epic.status == "done"
    } else if tasks
        .iter()
        .any(|&status| matches!(status, "done" | "in_progress" | "in_review" | "blocked"))
    {
        matches!(
            epic.status.as_str(),
            "in_progress" | "in_review" | "blocked"
        )
    } else {
        matches!(epic.status.as_str(), "backlog" | "todo")
    };
    if !consistent {
        return Err(format!(
            "Epic '{}' status '{}' contradicts its task states.",
            epic.key, epic.status
        ));
    }
    Ok(())
}

pub fn detect_cycles(adj: &BTreeMap<&str, Vec<&str>>) -> Result<(), String> {
    // Iterative three-color DFS: 0 = unvisited, 1 = visiting, 2 = done.
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    let mut path: Vec<&str> = Vec::new();
    let mut frames: Vec<(&str, usize)> = Vec::new();
    for &start_node in adj.keys() {
        if state.get(start_node).copied().unwrap_or(0) != 0 {
            continue;
        }
        state.insert(start_node, 1);
        path.push(start_node);
        frames.push((start_node, 0));
        while let Some((node, next_idx)) = frames.last_mut() {
            let cur = *node;
            let neighbors = adj.get(cur).map(Vec::as_slice).unwrap_or(&[]);
            if let Some(&next) = neighbors.get(*next_idx) {
                *next_idx += 1;
                let st = state.get(next).copied().unwrap_or(0);
                if st == 1 {
                    let start = path.iter().position(|&n| n == next).unwrap_or(0);
                    let mut cycle: Vec<&str> = path[start..].to_vec();
                    cycle.push(next);
                    return Err(format!(
                        "Dependency cycle detected in plan/: {}",
                        cycle.join(" -> ")
                    ));
                }
                if st == 0 {
                    state.insert(next, 1);
                    path.push(next);
                    frames.push((next, 0));
                }
            } else {
                frames.pop();
                path.pop();
                state.insert(cur, 2);
            }
        }
    }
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
    reject_symlink_ancestors(&repo_root.join("plan"))?;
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
    reject_symlink_ancestors(&plan_dir)?;
    match fs::symlink_metadata(&plan_dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!("SKIP: plan/ directory not present yet.");
            return Ok(());
        }
        Err(e) => return Err(format!("Failed inspecting plan/: {e}")),
        Ok(meta) if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() => {
            return Err("plan/ must be a regular non-symlink directory.".to_owned());
        }
        Ok(_) => {}
    }
    let model = load_plan(repo_root)?;
    let readme_path = plan_dir.join("README.md");
    let current = read_regular_utf8_capped(&readme_path, MAX_PLAN_README_BYTES)
        .map_err(|e| format!("Failed reading plan/README.md: {e}"))?;
    let expected = render_readme(&current, &model)?;
    if current != expected {
        return Err("plan/README.md is out of sync. Run `cargo xtask plan sync`.".to_owned());
    }
    if model
        .tasks
        .iter()
        .any(|task| task.status == "done" && !task.satisfies_gates.is_empty())
    {
        let passed = crate::gates::passed_gate_ids(repo_root)?;
        for (task, gate) in nonpassing_gate_claims(&model, &passed) {
            eprintln!("WARN: Done task {task} contributes to gate {gate}, which has not passed.");
        }
    }
    println!(
        "OK: plan check passed ({} epics, {} tasks, zero cycles).",
        model.epics.len(),
        model.tasks.len()
    );
    Ok(())
}

fn nonpassing_gate_claims<'a>(
    model: &'a PlanModel,
    passed: &BTreeSet<String>,
) -> Vec<(&'a str, &'a str)> {
    model
        .tasks
        .iter()
        .filter(|task| task.status == "done")
        .flat_map(|task| {
            task.satisfies_gates
                .iter()
                .filter(|gate| !passed.contains(gate.as_str()))
                .map(|gate| (task.key.as_str(), gate.as_str()))
        })
        .collect()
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

fn sanitize_md_cell(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            out.push(' ');
        } else if crate::is_control_or_invisible(ch) {
            continue;
        } else if ch == '|' {
            out.push_str("\\|");
        } else {
            out.push(ch);
        }
    }
    out
}

fn sanitize_mermaid_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(54));
    for ch in raw.chars() {
        if out.chars().count() >= 54 {
            break;
        }
        if matches!(ch, '\n' | '\r' | '\t') {
            out.push(' ');
        } else if crate::is_control_or_invisible(ch) {
            continue;
        } else if matches!(ch, '"' | '[' | ']' | '`') {
            out.push('\'');
        } else {
            out.push(ch);
        }
    }
    out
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
            e.key,
            e.rel_path,
            e.status,
            e.priority,
            sanitize_md_cell(&e.milestone),
            sanitize_md_cell(&e.title)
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
        let short = sanitize_mermaid_label(&t.title);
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
            "| [`{}`]({}) | `{}` | `{}` | `{}` | `{}` | {} | {deps} | {} |\n",
            t.key,
            t.rel_path,
            t.status,
            t.priority,
            t.epic,
            sanitize_md_cell(&t.milestone),
            sanitize_md_cell(&gates),
            sanitize_md_cell(&t.title)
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
        if trimmed.chars().any(crate::is_control_or_invisible) {
            return Err(format!(
                "{rel}: metadata contains forbidden control or invisible characters."
            ));
        }
        let Some((raw_k, raw_v)) = trimmed.split_once('=') else {
            return Err(format!("{rel}: invalid metadata line '{trimmed}'."));
        };
        let key = if section.is_empty() {
            raw_k.trim().to_owned()
        } else {
            format!("{section}.{}", raw_k.trim())
        };
        if kv.contains_key(&key) || arrays.contains_key(&key) {
            return Err(format!("{rel}: duplicate metadata field '{key}'."));
        }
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
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\'
                && let Some(next) = chars.next()
            {
                match next {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else {
                out.push(ch);
            }
        }
        out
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
    use std::sync::atomic::{AtomicU64, Ordering};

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
    fn rejects_epic_status_that_contradicts_its_tasks() -> Result<(), String> {
        let epic = |status| {
            parse_item(
                "./epics/ep1.md",
                &SAMPLE_EPIC.replace("in_progress", status),
                "epic",
            )
        };
        let task = |key, status| {
            parse_item(
                "./tasks/task.md",
                &format!(
                    "{META_MARKER}\n```toml\nkind = \"task\"\nkey = \"{key}\"\n\
                     title = \"Task\"\nstatus = \"{status}\"\npriority = \"P0\"\nepic = \"EP-1\"\n```"
                ),
                "task",
            )
        };
        let model = |epic_status, second_task| -> Result<_, String> {
            Ok(PlanModel {
                epics: vec![epic(epic_status)?],
                tasks: vec![task("T-1", "done")?, task("T-2", second_task)?],
            })
        };
        assert!(validate_model(&model("todo", "in_progress")?).is_err());
        assert!(validate_model(&model("done", "in_progress")?).is_err());
        assert!(validate_model(&model("in_progress", "in_progress")?).is_ok());
        assert!(validate_model(&model("in_progress", "done")?).is_err());
        assert!(validate_model(&model("done", "cancelled")?).is_ok());
        Ok(())
    }

    #[test]
    fn reports_only_nonpassing_gate_claims_from_done_tasks() -> Result<(), String> {
        let task = |key, status| {
            parse_item(
                "./tasks/task.md",
                &format!(
                    "{META_MARKER}\n```toml\nkind = \"task\"\nkey = \"{key}\"\n\
                     title = \"Task\"\nstatus = \"{status}\"\npriority = \"P0\"\n\
                     epic = \"EP-1\"\n[ext]\nsatisfies_gates = [\"G0\", \"G1\"]\n```"
                ),
                "task",
            )
        };
        let model = PlanModel {
            epics: vec![parse_item("./epics/ep1.md", SAMPLE_EPIC, "epic")?],
            tasks: vec![task("T-1", "done")?, task("T-2", "in_progress")?],
        };
        assert_eq!(
            nonpassing_gate_claims(&model, &BTreeSet::from(["G0".to_owned()])),
            vec![("T-1", "G1")],
        );
        Ok(())
    }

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

    #[test]
    fn rejects_duplicate_keys_invalid_key_chars_and_sanitizes_dag_and_tables() {
        let dup_meta = "\
<!-- srx:plan:meta -->
```toml
kind = \"epic\"
key = \"EP-1\"
key = \"EP-2\"
title = \"Core\"
status = \"in_progress\"
priority = \"P0\"
```
";
        assert!(parse_item("./epics/dup.md", dup_meta, "epic").is_err());

        let bad_model = PlanModel {
            epics: vec![PlanItem {
                key: "EP 1;evil".to_owned(),
                kind: "epic".to_owned(),
                title: "A | B\nC".to_owned(),
                status: "todo".to_owned(),
                priority: "P0".to_owned(),
                epic: String::new(),
                milestone: "M1".to_owned(),
                depends_on: Vec::new(),
                satisfies_gates: Vec::new(),
                rel_path: "./epics/bad.md".to_owned(),
            }],
            tasks: Vec::new(),
        };
        assert!(validate_model(&bad_model).is_err());

        let ok_model = PlanModel {
            epics: vec![PlanItem {
                key: "EP-1".to_owned(),
                kind: "epic".to_owned(),
                title: "Pipe | Title\u{202E}".to_owned(),
                status: "todo".to_owned(),
                priority: "P0".to_owned(),
                epic: String::new(),
                milestone: "M1".to_owned(),
                depends_on: Vec::new(),
                satisfies_gates: Vec::new(),
                rel_path: "./epics/ep1.md".to_owned(),
            }],
            tasks: vec![PlanItem {
                key: "T-1".to_owned(),
                kind: "task".to_owned(),
                title: "Break ]\"[ `edge`\nline2".to_owned(),
                status: "todo".to_owned(),
                priority: "P0".to_owned(),
                epic: "EP-1".to_owned(),
                milestone: "M1".to_owned(),
                depends_on: Vec::new(),
                satisfies_gates: Vec::new(),
                rel_path: "./tasks/t1.md".to_owned(),
            }],
        };
        assert!(validate_model(&ok_model).is_ok());
        let rendered = render_readme(README_TEMPLATE, &ok_model).unwrap_or_default();
        assert!(rendered.contains("Pipe \\| Title"));
        assert!(!rendered.contains('\u{202E}'));
        assert!(rendered.contains("n_T_1[\"[TODO] Break ''' 'edge' line2\"]"));

        // Iterative cycle detector handles cycles cleanly.
        let mut cyc = BTreeMap::new();
        cyc.insert("A", vec!["B"]);
        cyc.insert("B", vec!["A"]);
        let err = detect_cycles(&cyc).err().unwrap_or_default();
        assert!(err.contains("A -> B -> A"), "unexpected: {err}");
    }

    #[test]
    fn check_fails_closed_on_symlinked_plan_and_skips_missing() {
        let clean = sanitize_mermaid_label("Fix \u{202E}tag");
        assert_eq!(clean, "Fix tag");

        let dir = temp_dir("symplan");
        let _ = fs::remove_dir_all(dir.join("plan"));
        assert!(check(&dir).is_ok());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real_plan = dir.join("real_plan");
            assert!(fs::create_dir_all(&real_plan).is_ok());
            assert!(symlink(&real_plan, dir.join("plan")).is_ok());
            assert!(check(&dir).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
