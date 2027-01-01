use crate::fs;
use std::path::{Path, PathBuf};

pub const MAX_SUGGESTIONS: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathSuggestion {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub struct PathCompletion {
    pub base_prefix: String,
    pub typed: String,
    pub suggestions: Vec<PathSuggestion>,
    pub total_matches: usize,
    pub selected: Option<usize>,
}

impl PathCompletion {
    pub fn base_text(&self) -> String {
        let mut text = self.base_prefix.clone();
        text.push_str(&self.typed);
        text
    }
}

fn split_segment(text: &str) -> (&str, &str) {
    match text.rfind('/') {
        Some(ix) => (&text[..=ix], &text[ix + 1..]),
        None => ("", text),
    }
}

fn base_dir_for(prefix: &str, home: &Path) -> PathBuf {
    let dir_part = prefix.strip_suffix('/').unwrap_or(prefix);
    if dir_part.is_empty() {
        if prefix.starts_with('/') {
            PathBuf::from("/")
        } else {
            home.to_path_buf()
        }
    } else if dir_part == "~" {
        home.to_path_buf()
    } else if let Some(rest) = dir_part.strip_prefix("~/") {
        home.join(rest)
    } else {
        let path = PathBuf::from(dir_part);
        if path.is_absolute() {
            path
        } else {
            home.join(path)
        }
    }
}

pub fn complete_path(text: &str, home: &Path, show_hidden: bool) -> Option<PathCompletion> {
    let (prefix, typed) = split_segment(text);
    let dir = base_dir_for(prefix, home);
    let reader = std::fs::read_dir(&dir).ok()?;
    let folded_typed = fs::fold_text(typed);
    let hidden_allowed = show_hidden || typed.starts_with('.');
    let mut suggestions: Vec<PathSuggestion> = Vec::new();
    let mut total_matches = 0usize;
    for item in reader.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.is_empty() {
            continue;
        }
        if name.starts_with('.') && !hidden_allowed {
            continue;
        }
        if !fs::fold_text(&name).starts_with(&folded_typed) {
            continue;
        }
        let path = item.path();
        let is_dir = std::fs::metadata(&path)
            .map(|meta| meta.is_dir())
            .unwrap_or(false);
        total_matches += 1;
        suggestions.push(PathSuggestion { name, path, is_dir });
    }
    if suggestions.is_empty() {
        return None;
    }
    suggestions.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| fs::natural_cmp(&a.name, &b.name))
    });
    suggestions.truncate(MAX_SUGGESTIONS);
    Some(PathCompletion {
        base_prefix: prefix.to_string(),
        typed: typed.to_string(),
        suggestions,
        total_matches,
        selected: None,
    })
}

fn chars_equal_fold(a: char, b: char) -> bool {
    if a == b {
        return true;
    }
    let folded_a = fs::fold_text(&a.to_string());
    let folded_b = fs::fold_text(&b.to_string());
    let mut fa = folded_a.chars();
    let mut fb = folded_b.chars();
    fa.next() == fb.next() && fa.next().is_none() && fb.next().is_none()
}

pub fn inline_suffix(completion: &PathCompletion) -> Option<String> {
    if completion.typed.is_empty() || completion.suggestions.is_empty() {
        return None;
    }
    let first = &completion.suggestions[0].name;
    let mut prefix_chars: Vec<char> = first.chars().collect();
    for suggestion in &completion.suggestions[1..] {
        let other: Vec<char> = suggestion.name.chars().collect();
        let mut common = 0usize;
        while common < prefix_chars.len()
            && common < other.len()
            && chars_equal_fold(prefix_chars[common], other[common])
        {
            common += 1;
        }
        prefix_chars.truncate(common);
        if prefix_chars.is_empty() {
            break;
        }
    }
    let typed_chars = completion.typed.chars().count();
    if prefix_chars.len() < typed_chars {
        return None;
    }
    let suffix: String = prefix_chars[typed_chars..].iter().collect();
    let unique_dir = completion.suggestions.len() == 1 && completion.suggestions[0].is_dir;
    if suffix.is_empty() {
        if unique_dir { Some("/".into()) } else { None }
    } else if unique_dir {
        Some(format!("{suffix}/"))
    } else {
        Some(suffix)
    }
}

pub fn apply_suggestion(completion: &PathCompletion, index: usize) -> String {
    let Some(suggestion) = completion.suggestions.get(index) else {
        return completion.base_text();
    };
    let mut text = completion.base_prefix.clone();
    text.push_str(&suggestion.name);
    if suggestion.is_dir {
        text.push('/');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs as stdfs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fm-path-completion-{tag}-{}", std::process::id()));
        let _ = stdfs::remove_dir_all(&dir);
        stdfs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_tree(tag: &str) -> PathBuf {
        let root = temp_dir(tag);
        for dir in ["DeepSeek_APK", "Descargas", "Documentos", "sub"] {
            stdfs::create_dir_all(root.join(dir)).unwrap();
        }
        stdfs::create_dir_all(root.join("sub/Archivo")).unwrap();
        stdfs::write(root.join("dato.txt"), b"x").unwrap();
        stdfs::write(root.join(".oculto"), b"x").unwrap();
        stdfs::write(root.join("sub/Archivo/nota.md"), b"x").unwrap();
        root
    }

    #[test]
    fn matches_prefix_case_insensitively_and_orders_folders_first() {
        let root = sample_tree("prefix");
        let text = format!("{}/D", root.display());
        let completion = complete_path(&text, &root, false).unwrap();
        assert_eq!(completion.typed, "D");
        let names: Vec<&str> = completion
            .suggestions
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec!["DeepSeek_APK", "Descargas", "Documentos", "dato.txt"]
        );
        assert!(completion.suggestions[0].is_dir);
        assert!(!completion.suggestions[3].is_dir);
        assert!(inline_suffix(&completion).is_none());

        let lower = format!("{}/d", root.display());
        let completion = complete_path(&lower, &root, false).unwrap();
        assert_eq!(completion.suggestions.len(), 4);

        let hidden = format!("{}/.o", root.display());
        let completion = complete_path(&hidden, &root, false).unwrap();
        assert_eq!(completion.suggestions.len(), 1);
        assert_eq!(completion.suggestions[0].name, ".oculto");
        let hidden_off = complete_path(&hidden, &root, false).unwrap();
        assert_eq!(hidden_off.suggestions[0].name, ".oculto");
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn unique_folder_suggests_inline_suffix_with_slash() {
        let root = sample_tree("inline");
        let text = format!("{}/Des", root.display());
        let completion = complete_path(&text, &root, false).unwrap();
        assert_eq!(completion.suggestions.len(), 1);
        assert_eq!(inline_suffix(&completion).as_deref(), Some("cargas/"));
        assert_eq!(
            apply_suggestion(&completion, 0),
            format!("{}/Descargas/", root.display())
        );
        assert_eq!(
            format!("{}{}", text, inline_suffix(&completion).unwrap()),
            format!("{}/Descargas/", root.display())
        );

        let doc = format!("{}/Doc", root.display());
        let completion = complete_path(&doc, &root, false).unwrap();
        assert_eq!(inline_suffix(&completion).as_deref(), Some("umentos/"));

        let exact = format!("{}/Descargas", root.display());
        let completion = complete_path(&exact, &root, false).unwrap();
        assert_eq!(inline_suffix(&completion).as_deref(), Some("/"));
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn common_prefix_extends_multiple_matches_without_slash() {
        let root = temp_dir("common");
        for name in ["Alfa", "Albatros", "Almacen"] {
            stdfs::create_dir_all(root.join(name)).unwrap();
        }
        let text = format!("{}/A", root.display());
        let completion = complete_path(&text, &root, false).unwrap();
        assert_eq!(completion.suggestions.len(), 3);
        assert_eq!(inline_suffix(&completion).as_deref(), Some("l"));
        let text = format!("{}/Al", root.display());
        let completion = complete_path(&text, &root, false).unwrap();
        assert_eq!(inline_suffix(&completion), None);
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn file_suggestion_has_no_slash_and_restores_base_text() {
        let root = sample_tree("file");
        let text = format!("{}/dat", root.display());
        let completion = complete_path(&text, &root, false).unwrap();
        assert_eq!(completion.suggestions.len(), 1);
        assert!(!completion.suggestions[0].is_dir);
        assert_eq!(inline_suffix(&completion).as_deref(), Some("o.txt"));
        assert_eq!(
            apply_suggestion(&completion, 0),
            format!("{}/dato.txt", root.display())
        );
        assert_eq!(completion.base_text(), text);
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn relative_paths_resolve_from_home_like_thunar() {
        let root = sample_tree("relative");
        stdfs::create_dir_all(root.join(".local")).unwrap();
        let completion = complete_path("sub/Ar", &root, false).unwrap();
        assert_eq!(completion.base_prefix, "sub/");
        assert_eq!(completion.typed, "Ar");
        assert_eq!(completion.suggestions[0].name, "Archivo");
        assert_eq!(apply_suggestion(&completion, 0), "sub/Archivo/");

        let hidden = complete_path(".loc", &root, false).unwrap();
        assert_eq!(hidden.base_prefix, "");
        assert_eq!(hidden.typed, ".loc");
        assert_eq!(hidden.suggestions[0].name, ".local");
        assert_eq!(apply_suggestion(&hidden, 0), ".local/");

        let completion = complete_path("~/Des", &root, false).unwrap();
        assert_eq!(completion.base_prefix, "~/");
        assert_eq!(apply_suggestion(&completion, 0), "~/Descargas/");
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn trailing_slash_lists_children_without_inline_suffix() {
        let root = sample_tree("slash");
        let text = format!("{}/", root.display());
        let completion = complete_path(&text, &root, false).unwrap();
        assert_eq!(completion.typed, "");
        assert_eq!(completion.base_prefix, text);
        assert!(inline_suffix(&completion).is_none());
        let names: Vec<&str> = completion
            .suggestions
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert!(!names.contains(&".oculto"));
        assert_eq!(
            apply_suggestion(&completion, 0),
            format!("{}/DeepSeek_APK/", root.display())
        );
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn truncates_visible_suggestions_but_reports_total() {
        let root = temp_dir("truncate");
        for ix in 0..(MAX_SUGGESTIONS + 3) {
            stdfs::write(root.join(format!("item{ix:02}.txt")), b"x").unwrap();
        }
        let text = format!("{}/item", root.display());
        let completion = complete_path(&text, &root, false).unwrap();
        assert_eq!(completion.suggestions.len(), MAX_SUGGESTIONS);
        assert_eq!(completion.total_matches, MAX_SUGGESTIONS + 3);
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn missing_directory_and_no_matches_return_none() {
        let root = sample_tree("none");
        assert!(complete_path(&format!("{}/zzz", root.display()), &root, false).is_none());
        assert!(complete_path("/definitely/missing/path/x", &root, false).is_none());
        let _ = stdfs::remove_dir_all(&root);
    }
}
