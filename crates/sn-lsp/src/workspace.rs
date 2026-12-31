//! Workspace-wide `sn.toml` discovery, path-dependency traversal, and source merging.

use crate::analysis::DocumentState;
use crate::manifest_local::{self, DepotIndex};
use crate::text_pos::PositionEncoding;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::{Path, PathBuf};

const MAX_ANCESTOR_DEPTH: usize = 8;
const MAX_SCAN_DEPTH: usize = 3;
const MAX_SCAN_ENTRIES_PER_DIR: usize = 4_096;
const MAX_WORKSPACE_FILES: usize = 8_192;
const MAX_WORKSPACE_MANIFESTS: usize = 256;
const MAX_SOURCE_FILE_BYTES: usize = 8 * 1024 * 1024;

fn is_regular_non_symlink_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn is_regular_non_symlink_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_dir())
}

fn read_regular_text_capped(path: &Path, max_bytes: usize) -> Option<String> {
    manifest_local::check_safe_ancestors_nofollow(path).ok()?;
    let pre = fs::symlink_metadata(path).ok()?;
    if crate::is_symlink_or_reparse(&pre)
        || !pre.file_type().is_file()
        || pre.len() > max_bytes as u64
    {
        return None;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts.open(path).ok()?;
    let post = file.metadata().ok()?;
    if crate::is_symlink_or_reparse(&post)
        || !post.file_type().is_file()
        || post.len() > max_bytes as u64
    {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return None;
        }
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap).read_to_end(&mut buf).ok()?;
    if buf.len() > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// Shared read-only view of open buffers, workspace root, folders, and optional air-gapped depot.
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceScope<'a> {
    pub open_docs: &'a BTreeMap<String, DocumentState>,
    pub workspace_root: Option<&'a Path>,
    pub workspace_folders: &'a [PathBuf],
    pub depot_dir: Option<&'a Path>,
    /// Unit of every LSP `character` in results built from this scope.
    pub position_encoding: PositionEncoding,
}

/// Returns `true` when normalized `path` lies strictly inside normalized `dir`.
pub fn is_path_inside_dir(path: &Path, dir: &Path) -> bool {
    normalize_path(path).starts_with(normalize_path(dir))
}

fn lexical_normalize(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut out = PathBuf::new();
    let mut has_root = false;
    let mut normal_depth = 0usize;
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => {
                out.push(prefix.as_os_str());
            }
            Component::RootDir => {
                out.push(comp.as_os_str());
                has_root = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if normal_depth > 0 {
                    out.pop();
                    normal_depth -= 1;
                } else if !has_root {
                    out.push(comp.as_os_str());
                }
            }
            Component::Normal(seg) => {
                out.push(seg);
                normal_depth += 1;
            }
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Normalizes a filesystem path into a stable lookup key.
pub fn normalize_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| lexical_normalize(path))
}

fn percent_encode_uri_path(raw: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b':' | b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Converts a local filesystem path into a `file://` URI.
pub fn path_to_file_uri(path: &Path) -> String {
    let norm = normalize_path(path);
    let raw = norm.display().to_string().replace('\\', "/");
    let encoded = if let Some(rest) = raw.strip_prefix("//?/") {
        format!("//?/{}", percent_encode_uri_path(rest))
    } else {
        percent_encode_uri_path(&raw)
    };
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

fn is_safe_depot_dir_name(name: &str) -> bool {
    manifest_local::validate_safe_depot_dir_name(name).is_ok()
}

/// Walks up at most `MAX_ANCESTOR_DEPTH` ancestors from `doc_path` to locate `sn.toml`.
pub fn find_package_manifest(doc_path: &Path) -> Option<PathBuf> {
    let start = if is_regular_non_symlink_file(doc_path) {
        doc_path.parent()?
    } else {
        doc_path.parent().unwrap_or(doc_path)
    };
    manifest_local::check_safe_ancestors_nofollow(start).ok()?;
    let mut current = Some(start);
    for _ in 0..MAX_ANCESTOR_DEPTH {
        let dir = current?;
        if fs::symlink_metadata(dir).is_ok_and(|m| crate::is_symlink_or_reparse(&m)) {
            return None;
        }
        let candidate = dir.join("sn.toml");
        if manifest_local::check_safe_ancestors_nofollow(&candidate).is_ok()
            && is_regular_non_symlink_file(&candidate)
        {
            return Some(normalize_path(&candidate));
        }
        current = dir.parent();
    }
    None
}

/// Recursively collects `.sn` files belonging to `manifest_path` and its local path dependencies.
pub fn collect_package_files(manifest_path: &Path) -> Vec<PathBuf> {
    collect_package_files_with_depot(manifest_path, None)
}

/// Recursively collects `.sn` files, resolving dependencies strictly from `depot_dir` when set.
pub fn collect_package_files_with_depot(
    manifest_path: &Path,
    depot_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let loaded_depot = depot_dir.map(|dir| (dir, manifest_local::load_depot_index(dir).ok()));
    let depot_ref = loaded_depot.as_ref().map(|(dir, idx)| (*dir, idx.as_ref()));
    let mut visited_manifests = BTreeSet::new();
    let mut files = BTreeSet::new();
    collect_pkg_recursive(manifest_path, depot_ref, &mut visited_manifests, &mut files);
    files.into_iter().collect()
}

fn collect_pkg_recursive(
    manifest_path: &Path,
    depot: Option<(&Path, Option<&DepotIndex>)>,
    visited_manifests: &mut BTreeSet<PathBuf>,
    files: &mut BTreeSet<PathBuf>,
) {
    if visited_manifests.len() >= MAX_WORKSPACE_MANIFESTS {
        return;
    }
    if manifest_local::check_safe_ancestors_nofollow(manifest_path).is_err()
        || !is_regular_non_symlink_file(manifest_path)
    {
        return;
    }
    let norm_manifest = normalize_path(manifest_path);
    if !visited_manifests.insert(norm_manifest.clone()) {
        return;
    }
    let Some(root_dir) = norm_manifest.parent() else {
        return;
    };
    let src_dir = root_dir.join("src");
    if is_regular_non_symlink_dir(&src_dir) {
        collect_sn_dir(&src_dir, 0, files);
    } else {
        collect_sn_dir(root_dir, 0, files);
    }
    let Some(manifest_text) = read_regular_text_capped(&norm_manifest, MAX_SOURCE_FILE_BYTES)
    else {
        return;
    };
    let Ok(manifest) = manifest_local::parse_manifest(&manifest_text) else {
        return;
    };
    for (dep_name, dep) in &manifest.dependencies {
        if visited_manifests.len() >= MAX_WORKSPACE_MANIFESTS {
            break;
        }
        let dep_manifest = if let Some((depot_dir, maybe_index)) = depot {
            let Some(index) = maybe_index else {
                continue;
            };
            if manifest_local::check_safe_ancestors_nofollow(depot_dir).is_err()
                || !is_regular_non_symlink_dir(depot_dir)
            {
                continue;
            }
            let Some(entry) = index.packages.get(dep_name) else {
                continue;
            };
            if !is_safe_depot_dir_name(&entry.dir_name) {
                continue;
            }
            let dep_dir = depot_dir.join(&entry.dir_name);
            if !is_regular_non_symlink_dir(&dep_dir) {
                continue;
            }
            let candidate = dep_dir.join("sn.toml");
            if !is_path_inside_dir(&candidate, depot_dir) {
                continue;
            }
            candidate
        } else {
            if dep.path.trim().is_empty()
                || dep.path.contains('\\')
                || dep.path.contains(':')
                || dep.path.starts_with('/')
                || Path::new(&dep.path).is_absolute()
                || dep
                    .path
                    .chars()
                    .any(|c| c.is_control() || crate::scrub::is_disallowed_invisible(c))
            {
                continue;
            }
            let dep_dir = root_dir.join(&dep.path);
            if manifest_local::check_safe_ancestors_nofollow(&dep_dir).is_err()
                || !is_regular_non_symlink_dir(&dep_dir)
            {
                continue;
            }
            dep_dir.join("sn.toml")
        };
        if is_regular_non_symlink_file(&dep_manifest) {
            collect_pkg_recursive(&dep_manifest, depot, visited_manifests, files);
        }
    }
}

fn collect_sn_dir(dir: &Path, depth: usize, files: &mut BTreeSet<PathBuf>) {
    if depth > 6
        || files.len() >= MAX_WORKSPACE_FILES
        || (depth == 0 && manifest_local::check_safe_ancestors_nofollow(dir).is_err())
        || !is_regular_non_symlink_dir(dir)
    {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .take(MAX_SCAN_ENTRIES_PER_DIR)
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if files.len() >= MAX_WORKSPACE_FILES {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if crate::is_symlink_or_reparse(&meta) {
            continue;
        }
        if meta.file_type().is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if matches!(name, "target" | ".git" | "node_modules") {
                continue;
            }
            collect_sn_dir(&path, depth + 1, files);
        } else if meta.file_type().is_file()
            && path.extension().and_then(|e| e.to_str()) == Some("sn")
        {
            files.insert(normalize_path(&path));
        }
    }
}

/// Discovers `sn.toml` manifests inside `root` up to `MAX_SCAN_DEPTH`.
pub fn discover_workspace_manifests(root: &Path) -> Vec<PathBuf> {
    if manifest_local::check_safe_ancestors_nofollow(root).is_err() {
        return Vec::new();
    }
    let mut manifests = BTreeSet::new();
    scan_manifests(root, 0, &mut manifests);
    manifests.into_iter().collect()
}

fn scan_manifests(dir: &Path, depth: usize, out: &mut BTreeSet<PathBuf>) {
    if depth > MAX_SCAN_DEPTH
        || out.len() >= MAX_WORKSPACE_MANIFESTS
        || !is_regular_non_symlink_dir(dir)
    {
        return;
    }
    let manifest = dir.join("sn.toml");
    if is_regular_non_symlink_file(&manifest) {
        out.insert(normalize_path(&manifest));
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs: Vec<PathBuf> = entries
        .take(MAX_SCAN_ENTRIES_PER_DIR)
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| is_regular_non_symlink_dir(p))
        .collect();
    subdirs.sort();
    for sub in subdirs {
        if out.len() >= MAX_WORKSPACE_MANIFESTS {
            break;
        }
        let name = sub.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(name, "target" | ".git" | "node_modules") {
            continue;
        }
        scan_manifests(&sub, depth + 1, out);
    }
}

/// Merges disk `.sn` sources from discovered `sn.toml` packages with `open_docs` taking precedence.
pub fn collect_workspace_sources(
    active_doc: Option<&DocumentState>,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
) -> BTreeMap<PathBuf, String> {
    collect_workspace_sources_with_depot(
        active_doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: PositionEncoding::default(),
        },
    )
}

/// Merges disk `.sn` sources using `scope`, resolving deps strictly from `scope.depot_dir` when set.
pub fn collect_workspace_sources_with_depot(
    active_doc: Option<&DocumentState>,
    scope: WorkspaceScope<'_>,
) -> BTreeMap<PathBuf, String> {
    let mut manifests = BTreeSet::new();
    if let Some(doc) = active_doc
        && let Some(m) = find_package_manifest(Path::new(&doc.path))
    {
        manifests.insert(m);
    }
    for doc in scope.open_docs.values() {
        if let Some(m) = find_package_manifest(Path::new(&doc.path)) {
            manifests.insert(m);
        }
    }
    if let Some(root) = scope.workspace_root {
        for m in discover_workspace_manifests(root) {
            manifests.insert(m);
        }
    }
    for folder in scope.workspace_folders {
        for m in discover_workspace_manifests(folder) {
            manifests.insert(m);
        }
    }

    let mut sources = BTreeMap::new();
    for manifest in manifests {
        for path in collect_package_files_with_depot(&manifest, scope.depot_dir) {
            if let Some(text) = read_regular_text_capped(&path, MAX_SOURCE_FILE_BYTES) {
                sources.insert(path, text);
            }
        }
    }
    // Open buffers override disk contents so dirty edits stay immediately visible.
    for doc in scope.open_docs.values() {
        sources.insert(normalize_path(Path::new(&doc.path)), doc.text.clone());
    }
    if let Some(doc) = active_doc {
        sources.insert(normalize_path(Path::new(&doc.path)), doc.text.clone());
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn read_regular_text_capped_enforces_cap_and_skips_symlinks() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("sn-lsp-ws-{}-{nanos}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("a.sn");
        let _ = fs::write(&file, "pub fn a() -> U32 ! {} { 1 }\n");
        assert!(read_regular_text_capped(&file, 1024).is_some());
        assert!(read_regular_text_capped(&file, 4).is_none());

        #[cfg(unix)]
        {
            let link = dir.join("link.sn");
            let _ = std::os::unix::fs::symlink(&file, &link);
            assert!(read_regular_text_capped(&link, 1024).is_none());
            let link_dir = dir.join("link_dir");
            let _ = std::os::unix::fs::symlink(&dir, &link_dir);
            assert!(read_regular_text_capped(&link_dir.join("a.sn"), 1024).is_none());
            let mut collected = BTreeSet::new();
            collect_sn_dir(&dir, 0, &mut collected);
            assert_eq!(collected.len(), 1);
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lexical_containment_blocks_dotdot_escape_and_uri_percent_encodes_reserved_chars() {
        assert!(!is_path_inside_dir(
            Path::new("/nonexistent/depot/pkg/../../outside.sn"),
            Path::new("/nonexistent/depot")
        ));
        assert!(is_path_inside_dir(
            Path::new("/nonexistent/depot/pkg/./src/lib.sn"),
            Path::new("/nonexistent/depot")
        ));

        assert!(!is_safe_depot_dir_name(""));
        assert!(!is_safe_depot_dir_name(".."));
        assert!(!is_safe_depot_dir_name("../escape"));
        assert!(!is_safe_depot_dir_name("/etc"));
        assert!(!is_safe_depot_dir_name("pkg\0name"));
        assert!(!is_safe_depot_dir_name("CON"));
        assert!(!is_safe_depot_dir_name("pkg."));
        assert!(!is_safe_depot_dir_name("pkg "));
        assert!(!is_safe_depot_dir_name("C:pkg"));
        assert!(!is_safe_depot_dir_name("pkg\u{202E}"));
        assert!(!is_safe_depot_dir_name("pkg\u{FE00}"));
        assert!(is_safe_depot_dir_name("pkg-1.0.0"));

        let uri = path_to_file_uri(Path::new("/nonexistent/my dir/a#1?b%2.sn"));
        assert_eq!(uri, "file:///nonexistent/my%20dir/a%231%3Fb%252.sn");
        assert_eq!(
            crate::analysis::uri_to_path(&uri),
            "/nonexistent/my dir/a#1?b%2.sn"
        );
        assert_eq!(
            crate::analysis::uri_to_path("file://localhost/tmp/a.sn?v=1#L2"),
            "/tmp/a.sn"
        );
        assert_eq!(
            crate::analysis::uri_to_path("file:///c%3A/Users/dev/a.sn"),
            "c:/Users/dev/a.sn"
        );
        assert_eq!(
            crate::analysis::uri_to_path("file:////?/C:/Users/dev/a.sn"),
            "//?/C:/Users/dev/a.sn"
        );
        assert_eq!(crate::analysis::uri_to_path("file:///tmp/a%00b.sn"), "");
        assert_eq!(crate::analysis::uri_to_path("file://éééééééé"), "");
        assert_eq!(
            crate::analysis::uri_to_path("file:///éééééééé"),
            "/éééééééé"
        );
    }

    #[test]
    fn collect_package_files_blocks_absolute_symlink_ancestor_and_symlink_manifest_deps() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root =
            std::env::temp_dir().join(format!("sn-lsp-ws-deps-{}-{nanos}", std::process::id()));
        let app_dir = root.join("app");
        let good_dep = root.join("good_dep");
        let outside = root.join("outside");
        let _ = fs::create_dir_all(app_dir.join("src"));
        let _ = fs::create_dir_all(good_dep.join("src"));
        let _ = fs::create_dir_all(outside.join("src"));

        let _ = fs::write(
            app_dir.join("src/main.sn"),
            "pub fn main() -> U32 ! {} { 0 }\n",
        );
        let _ = fs::write(good_dep.join("sn.toml"), "[package]\nname = \"good_dep\"\n");
        let _ = fs::write(
            good_dep.join("src/lib.sn"),
            "pub fn ok() -> U32 ! {} { 1 }\n",
        );
        let _ = fs::write(outside.join("sn.toml"), "[package]\nname = \"outside\"\n");
        let _ = fs::write(
            outside.join("src/secret.sn"),
            "pub fn s() -> U32 ! {} { 2 }\n",
        );

        #[allow(unused_mut)]
        let mut deps = format!(
            "good = {{ path = \"../good_dep\" }}\n\
             abs_bad = {{ path = \"{}\" }}\n\
             drive_bad = {{ path = \"C:/bad\" }}\n\
             bs_bad = {{ path = \"..\\\\good_dep\" }}\n",
            outside.display().to_string().replace('\\', "/")
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym_manifest_dir = root.join("sym_manifest");
            let _ = fs::create_dir_all(sym_manifest_dir.join("src"));
            let _ = fs::write(
                sym_manifest_dir.join("src/hidden.sn"),
                "pub fn h() -> U32 ! {} { 3 }\n",
            );
            let _ = symlink(outside.join("sn.toml"), sym_manifest_dir.join("sn.toml"));

            let via_link = root.join("via_link");
            let _ = symlink(&outside, &via_link);
            deps.push_str("sym_man = { path = \"../sym_manifest\" }\n");
            deps.push_str("sym_anc = { path = \"../via_link\" }\n");
        }

        let app_manifest = app_dir.join("sn.toml");
        let _ = fs::write(
            &app_manifest,
            format!("[package]\nname = \"app\"\n[dependencies]\n{deps}"),
        );

        let files = collect_package_files(&app_manifest);
        assert!(files.contains(&normalize_path(&app_dir.join("src/main.sn"))));
        assert!(files.contains(&normalize_path(&good_dep.join("src/lib.sn"))));
        assert!(!files.contains(&normalize_path(&outside.join("src/secret.sn"))));
        #[cfg(unix)]
        assert!(!files.contains(&normalize_path(&root.join("sym_manifest/src/hidden.sn"))));

        #[cfg(unix)]
        {
            let link_app_manifest = root.join("app_link.toml");
            let _ = std::os::unix::fs::symlink(&app_manifest, &link_app_manifest);
            assert!(collect_package_files(&link_app_manifest).is_empty());
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn find_and_discover_reject_symlinked_ancestors() {
        use std::os::unix::fs::symlink;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root =
            std::env::temp_dir().join(format!("sn-lsp-ws-anc-{}-{nanos}", std::process::id()));
        let real_dir = root.join("real");
        let sub_dir = real_dir.join("sub");
        let _ = fs::create_dir_all(&sub_dir);
        let _ = fs::write(sub_dir.join("sn.toml"), "[package]\nname = \"pkg\"\n");
        let _ = fs::write(sub_dir.join("main.sn"), "pub fn main() -> U32 ! {} { 0 }\n");

        let link_dir = root.join("link");
        let _ = symlink(&real_dir, &link_dir);

        assert!(find_package_manifest(&link_dir.join("sub/main.sn")).is_none());
        assert!(discover_workspace_manifests(&link_dir.join("sub")).is_empty());
        assert!(find_package_manifest(&sub_dir.join("main.sn")).is_some());
        assert!(!discover_workspace_manifests(&sub_dir).is_empty());

        let _ = fs::remove_dir_all(&root);
    }
}
