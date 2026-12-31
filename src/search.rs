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

    pub fn as_str(self) -> &'static str {
        match self {
            SearchScope::AllSubfolders => "all",
            SearchScope::CurrentFolder => "current",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" | "all_subfolders" | "subfolders" | "todas" => Some(SearchScope::AllSubfolders),
            "current" | "current_folder" | "folder" | "carpeta" => Some(SearchScope::CurrentFolder),
            _ => None,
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
            scope: SearchScope::CurrentFolder,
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

#[allow(dead_code)]
pub fn matches_query(name: &str, query: &str) -> bool {
    score_query(name, query).is_some()
}

/// Relevance score for a name against a query: lower is better.
/// Every whitespace-separated term must match (AND).
pub fn score_query(name: &str, query: &str) -> Option<u32> {
    let terms = query_terms(query);
    score_terms(name, &terms)
}

fn query_terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(fs::fold_text).collect()
}

fn is_word_separator(ch: char) -> bool {
    matches!(ch, ' ' | '_' | '-' | '.' | '(' | '[')
}

fn term_score(lower: &str, term: &str) -> Option<u32> {
    if term.contains('*') || term.contains('?') {
        if !wildcard_match(lower, term) {
            return None;
        }
        let prefix: String = term
            .chars()
            .take_while(|ch| *ch != '*' && *ch != '?')
            .collect();
        if !prefix.is_empty() && lower.starts_with(&prefix) {
            return Some(0);
        }
        return Some(2);
    }
    if lower.starts_with(term) {
        return Some(0);
    }
    let mut word_start = false;
    for (idx, _) in lower.match_indices(term) {
        if idx == 0 {
            return Some(0);
        }
        if lower[..idx]
            .chars()
            .next_back()
            .is_some_and(is_word_separator)
        {
            word_start = true;
            break;
        }
    }
    if word_start {
        return Some(1);
    }
    if lower.contains(term) { Some(2) } else { None }
}

fn score_terms(name: &str, terms: &[String]) -> Option<u32> {
    if terms.is_empty() {
        return Some(0);
    }
    let lower = fs::fold_text(name);
    let mut total = 0u32;
    for term in terms {
        total = total.saturating_add(term_score(&lower, term)?);
    }
    Some(total)
}

fn sort_by_terms(entries: &mut [Entry], terms: &[String]) {
    entries.sort_by(|a, b| {
        let score_a = score_terms(&a.name, terms).unwrap_or(u32::MAX);
        let score_b = score_terms(&b.name, terms).unwrap_or(u32::MAX);
        score_a
            .cmp(&score_b)
            .then_with(|| fs::natural_cmp(&a.name, &b.name))
    });
}

/// Filters a folder listing in memory, sets the location on results and orders
/// them by relevance and then by natural name order.
pub fn filter_entries(
    entries: &[Entry],
    query: &str,
    show_hidden: bool,
    location: &str,
) -> Vec<Entry> {
    let terms = query_terms(query);
    if terms.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Entry> = entries
        .iter()
        .filter(|entry| {
            (show_hidden || !entry.hidden) && score_terms(&entry.name, &terms).is_some()
        })
        .cloned()
        .map(|mut entry| {
            if entry.location.is_empty() {
                entry.location = location.to_string();
            }
            entry
        })
        .collect();
    sort_by_terms(&mut out, &terms);
    out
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
    let terms = query_terms(query);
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
            if score_terms(&name, &terms).is_some() {
                let location = dir.to_string_lossy().into_owned();
                outcome
                    .entries
                    .push(fs::entry_for(path.clone(), name, location));
                if outcome.entries.len() >= options.max_results {
                    outcome.truncated = true;
                    sort_by_terms(&mut outcome.entries, &terms);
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
    sort_by_terms(&mut outcome.entries, &terms);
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
        let options = SearchOptions {
            scope: SearchScope::AllSubfolders,
            ..SearchOptions::default()
        };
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
        assert_eq!(SearchOptions::default().scope, SearchScope::CurrentFolder);
        let options = SearchOptions {
            scope: SearchScope::AllSubfolders,
            ..SearchOptions::default()
        };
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
            scope: SearchScope::AllSubfolders,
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
            scope: SearchScope::AllSubfolders,
            max_results: 2,
            ..SearchOptions::default()
        };
        let outcome = search_dir(&root, "txt", &options, &cancel).unwrap();
        assert_eq!(outcome.entries.len(), 2);
        assert!(outcome.truncated);

        let cancelled = AtomicBool::new(true);
        let options = SearchOptions {
            scope: SearchScope::AllSubfolders,
            ..SearchOptions::default()
        };
        let outcome = search_dir(&root, "txt", &options, &cancelled).unwrap();
        assert!(outcome.cancelled);
        assert!(outcome.entries.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn single_char_queries_use_full_relevance() {
        assert_eq!(score_query("foto.png", "f"), Some(0));
        assert_eq!(score_query("foto.png", "F"), Some(0));
        assert_eq!(score_query("foto.png", "o"), Some(2));
        assert_eq!(score_query("foto.png", "."), Some(2));
        assert_eq!(score_query("notas.md", "s"), Some(2));
        assert_eq!(score_query("notas.md", "m"), Some(1));
        assert_eq!(score_query("mi_archivo.txt", "a"), Some(1));
        assert_eq!(score_query("foto.png", "z"), None);
        assert_eq!(score_query("foto.png", "fo"), Some(0));
        assert!(matches_query("notas.md", "s"));
        assert!(matches_query("notas.md", "."));
        assert!(matches_query("Informe final.pdf", "f p"));
    }

    #[test]
    fn rerunning_search_reflects_renames_and_deletes() {
        let root = temp_dir("refresh");
        let file = root.join("notas.md");
        fs::write(&file, b"x").unwrap();
        let cancel = AtomicBool::new(false);
        let options = SearchOptions {
            scope: SearchScope::CurrentFolder,
            ..SearchOptions::default()
        };
        let outcome = search_dir(&root, "nota", &options, &cancel).unwrap();
        let names: Vec<&str> = outcome.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["notas.md"]);

        fs::rename(&file, root.join("nota_buscada.md")).unwrap();
        let outcome = search_dir(&root, "nota", &options, &cancel).unwrap();
        let names: Vec<&str> = outcome.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["nota_buscada.md"]);

        let filtered = filter_entries(
            &crate::fs::list_dir(&root).unwrap(),
            "nota",
            false,
            &root.to_string_lossy(),
        );
        let names: Vec<&str> = filtered.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["nota_buscada.md"]);

        fs::remove_file(root.join("nota_buscada.md")).unwrap();
        let outcome = search_dir(&root, "nota", &options, &cancel).unwrap();
        assert!(outcome.entries.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn word_start_and_substring_have_lower_priority() {
        assert_eq!(score_query("informe final.pdf", "inf"), Some(0));
        assert_eq!(score_query("informe final.pdf", "final"), Some(1));
        assert_eq!(score_query("informe final.pdf", "forme"), Some(2));
        assert_eq!(score_query("mi_archivo-2.txt", "archivo"), Some(1));
        assert_eq!(score_query("nota (copia).txt", "copia"), Some(1));
        assert_eq!(score_query("nota [copia].txt", "copia"), Some(1));
        assert_eq!(score_query("informe final.pdf", "final pdf"), Some(2));
        assert_eq!(score_query("informe final.pdf", "final jpg"), None);
    }

    #[test]
    fn query_matches_ignoring_accents_and_case() {
        assert!(matches_query("Carpeta España.txt", "carpeta espana"));
        assert!(matches_query("niño.png", "NINO"));
        assert!(matches_query("canción.mp3", "cancion"));
        assert!(matches_query("cancion.mp3", "canción"));
    }

    #[test]
    fn filter_entries_sets_location_and_orders_by_relevance() {
        let entries = vec![
            crate::fs::entry_for(
                PathBuf::from("/tmp/xinforme.txt"),
                "xinforme.txt".into(),
                String::new(),
            ),
            crate::fs::entry_for(
                PathBuf::from("/tmp/informe.txt"),
                "informe.txt".into(),
                String::new(),
            ),
            crate::fs::entry_for(
                PathBuf::from("/tmp/mi-informe.txt"),
                "mi-informe.txt".into(),
                String::new(),
            ),
            crate::fs::entry_for(
                PathBuf::from("/tmp/otro.txt"),
                "otro.txt".into(),
                String::new(),
            ),
        ];
        let filtered = filter_entries(&entries, "informe", false, "/tmp");
        let names: Vec<&str> = filtered.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["informe.txt", "mi-informe.txt", "xinforme.txt"]);
        assert!(filtered.iter().all(|e| e.location == "/tmp"));
        assert!(filter_entries(&entries, "   ", false, "/tmp").is_empty());
    }

    #[test]
    fn recursive_search_orders_by_relevance_then_name() {
        let root = temp_dir("relevance");
        fs::write(root.join("xnota.txt"), b"1").unwrap();
        fs::write(root.join("nota.txt"), b"1").unwrap();
        fs::write(root.join("mi-nota.txt"), b"1").unwrap();
        fs::write(root.join("b.txt"), b"1").unwrap();
        let cancel = AtomicBool::new(false);
        let outcome = search_dir(&root, "nota", &SearchOptions::default(), &cancel).unwrap();
        let names: Vec<&str> = outcome.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["nota.txt", "mi-nota.txt", "xnota.txt"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn does_not_follow_symlink_loops_and_reports_missing_root() {
        let root = build_tree("symlink");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, root.join("sub/loop")).unwrap();
        let cancel = AtomicBool::new(false);
        let options = SearchOptions {
            scope: SearchScope::AllSubfolders,
            ..SearchOptions::default()
        };
        let outcome = search_dir(&root, "c.txt", &options, &cancel).unwrap();
        assert_eq!(outcome.entries.len(), 1);
        assert!(!outcome.cancelled);

        let missing = root.join("no-existe");
        assert!(search_dir(&missing, "x", &SearchOptions::default(), &cancel).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
