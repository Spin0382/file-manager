use crate::fs::{self, Entry};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_RESULTS: usize = 2000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchScope {
    AllSubfolders,
    CurrentFolder,
}

impl SearchScope {
    pub fn label(self) -> &'static str {
        match self {
            SearchScope::AllSubfolders => "Todas las subcarpetas",
            SearchScope::CurrentFolder => "Carpeta actual",
        }
    }
}

#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub scope: SearchScope,
    pub show_hidden: bool,
    pub max_results: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            scope: SearchScope::AllSubfolders,
            show_hidden: false,
            max_results: MAX_RESULTS,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SearchOutcome {
    pub entries: Vec<Entry>,
    pub truncated: bool,
    pub cancelled: bool,
}

pub fn matches_query(name: &str, query: &str) -> bool {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.to_lowercase())
        .collect();
    matches_terms(name, &terms)
}

fn matches_terms(name: &str, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let lower = name.to_lowercase();
    terms.iter().all(|term| {
        if term.contains('*') || term.contains('?') {
            wildcard_match(&lower, term)
        } else {
            lower.contains(term.as_str())
        }
    })
}

pub fn wildcard_match(text: &str, pattern: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    let (mut ti, mut pi) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            ti += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn skip_dir(path: &Path) -> bool {
    matches!(
        path.to_str(),
        Some("/proc" | "/sys" | "/dev" | "/run" | "/snap")
    )
}

pub fn search_dir(
    root: &Path,
    query: &str,
    options: &SearchOptions,
    cancel: &AtomicBool,
) -> Result<SearchOutcome, String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.to_lowercase())
        .collect();
    let mut outcome = SearchOutcome::default();
    if terms.is_empty() {
        return Ok(outcome);
    }
    let meta =
        std::fs::metadata(root).map_err(|e| format!("No se pudo buscar en la carpeta: {e}"))?;
    if !meta.is_dir() {
        return Err("La ruta de búsqueda no es una carpeta".into());
    }
    let trash = crate::places::trash_dir();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut checked: u32 = 0;
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            outcome.cancelled = true;
            return Ok(outcome);
        }
        let Ok(reader) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in reader.flatten() {
            checked = checked.wrapping_add(1);
            if checked.is_multiple_of(32) && cancel.load(Ordering::Relaxed) {
                outcome.cancelled = true;
                return Ok(outcome);
            }
            let name = item.file_name().to_string_lossy().into_owned();
            let hidden = name.starts_with('.');
            if hidden && !options.show_hidden {
                continue;
            }
            let path = item.path();
            let file_type = item.file_type().ok();
            let is_symlink = file_type.as_ref().is_some_and(|t| t.is_symlink());
            let is_dir = file_type.as_ref().is_some_and(|t| t.is_dir());
            if matches_terms(&name, &terms) {
                let location = dir.to_string_lossy().into_owned();
                outcome
                    .entries
                    .push(fs::entry_for(path.clone(), name, location));
                if outcome.entries.len() >= options.max_results {
                    outcome.truncated = true;
                    return Ok(outcome);
                }
            }
            if options.scope == SearchScope::AllSubfolders
                && is_dir
                && !is_symlink
                && path != trash
                && !skip_dir(&path)
            {
                stack.push(path);
            }
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-search-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn build_tree(tag: &str) -> PathBuf {
        let root = temp_dir(tag);
        fs::create_dir_all(root.join("sub/deeper")).unwrap();
        fs::create_dir_all(root.join("sub2")).unwrap();
        fs::create_dir_all(root.join(".hiddendir")).unwrap();
        fs::write(root.join("a.txt"), b"a").unwrap();
        fs::write(root.join("sub/b.txt"), b"bb").unwrap();
        fs::write(root.join("sub/deeper/c.txt"), b"ccc").unwrap();
        fs::write(root.join("sub2/A.TXT"), b"dddd").unwrap();
        fs::write(root.join(".hidden.txt"), b"h").unwrap();
        fs::write(root.join(".hiddendir/d.txt"), b"hd").unwrap();
        root
    }

    #[test]
    fn query_matching_supports_substrings_wildcards_and_terms() {
        assert!(matches_query("Informe final.pdf", "informe"));
        assert!(matches_query("Informe final.pdf", "INFORME PDF"));
        assert!(matches_query("foto.png", "*.png"));
        assert!(matches_query("foto.png", "f?to.*"));
        assert!(!matches_query("foto.png", "*.jpg"));
        assert!(!matches_query("foto.png", "foto jpg"));
        assert!(matches_query("cualquier cosa", "   "));
    }

    #[test]
    fn wildcard_edge_cases() {
        assert!(wildcard_match("abc", "*"));
        assert!(wildcard_match("abc", "a*c"));
        assert!(wildcard_match("abc", "a**c"));
        assert!(wildcard_match("abc", "???"));
        assert!(!wildcard_match("abc", "??"));
        assert!(!wildcard_match("abc", "b*"));
        assert!(wildcard_match("", "*"));
        assert!(wildcard_match("", ""));
    }

    #[test]
    fn recursive_search_reports_locations_and_skips_hidden() {
        let root = build_tree("recursive");
        let cancel = AtomicBool::new(false);
        let options = SearchOptions::default();
        let outcome = search_dir(&root, "txt", &options, &cancel).unwrap();
        assert!(!outcome.cancelled);
        assert!(!outcome.truncated);
        let mut names: Vec<&str> = outcome.entries.iter().map(|e| e.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, vec!["A.TXT", "a.txt", "b.txt", "c.txt"]);
        let b = outcome.entries.iter().find(|e| e.name == "b.txt").unwrap();
        assert_eq!(b.location, root.join("sub").to_string_lossy());
        assert_eq!(b.size, 2);
        let a = outcome.entries.iter().find(|e| e.name == "a.txt").unwrap();
        assert_eq!(a.location, root.to_string_lossy());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn wildcard_and_current_folder_scope() {
        let root = build_tree("scope");
        let cancel = AtomicBool::new(false);
        let options = SearchOptions::default();
        let outcome = search_dir(&root, "*.txt", &options, &cancel).unwrap();
        assert_eq!(outcome.entries.len(), 4);

        let current = SearchOptions {
            scope: SearchScope::CurrentFolder,
            ..SearchOptions::default()
        };
        let outcome = search_dir(&root, "txt", &current, &cancel).unwrap();
        let names: Vec<&str> = outcome.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["a.txt"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hidden_entries_included_when_enabled() {
        let root = build_tree("hidden");
        let cancel = AtomicBool::new(false);
        let options = SearchOptions {
            show_hidden: true,
            ..SearchOptions::default()
        };
        let outcome = search_dir(&root, "txt", &options, &cancel).unwrap();
        let mut names: Vec<&str> = outcome.entries.iter().map(|e| e.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            vec![".hidden.txt", "A.TXT", "a.txt", "b.txt", "c.txt", "d.txt"]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn truncates_and_cancels() {
        let root = build_tree("truncate");
        let cancel = AtomicBool::new(false);
        let options = SearchOptions {
            max_results: 2,
            ..SearchOptions::default()
        };
        let outcome = search_dir(&root, "txt", &options, &cancel).unwrap();
        assert_eq!(outcome.entries.len(), 2);
        assert!(outcome.truncated);

        let cancelled = AtomicBool::new(true);
        let outcome = search_dir(&root, "txt", &SearchOptions::default(), &cancelled).unwrap();
        assert!(outcome.cancelled);
        assert!(outcome.entries.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn does_not_follow_symlink_loops_and_reports_missing_root() {
        let root = build_tree("symlink");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, root.join("sub/loop")).unwrap();
        let cancel = AtomicBool::new(false);
        let outcome = search_dir(&root, "c.txt", &SearchOptions::default(), &cancel).unwrap();
        assert_eq!(outcome.entries.len(), 1);
        assert!(!outcome.cancelled);

        let missing = root.join("no-existe");
        assert!(search_dir(&missing, "x", &SearchOptions::default(), &cancel).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
