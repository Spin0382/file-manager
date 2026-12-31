use crate::fs;
use crate::search;

pub fn matches_pattern(name: &str, pattern: &str, case_sensitive: bool) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    let wildcard = pattern.contains('*') || pattern.contains('?');
    let expanded = if wildcard {
        pattern.to_string()
    } else {
        format!("*{pattern}*")
    };
    if case_sensitive {
        search::wildcard_match(name, &expanded)
    } else {
        search::wildcard_match(&fs::fold_text(name), &fs::fold_text(&expanded))
    }
}

pub fn matching_indices(names: &[&str], pattern: &str, case_sensitive: bool) -> Vec<usize> {
    names
        .iter()
        .enumerate()
        .filter_map(|(ix, name)| matches_pattern(name, pattern, case_sensitive).then_some(ix))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_pattern_matches_anywhere_in_name() {
        assert!(matches_pattern("Informe final.pdf", "informe", false));
        assert!(matches_pattern("Informe final.pdf", "FINAL", false));
        assert!(matches_pattern("Informe final.pdf", "e f", false));
        assert!(!matches_pattern("Informe final.pdf", "foto", false));
        assert!(!matches_pattern("Informe final.pdf", "", false));
        assert!(!matches_pattern("Informe final.pdf", "   ", false));
    }

    #[test]
    fn wildcards_match_from_start_to_end() {
        assert!(matches_pattern("foto.png", "*.png", false));
        assert!(matches_pattern("foto.png", "f?to.*", false));
        assert!(matches_pattern("foto.png", "*", false));
        assert!(!matches_pattern("foto.png", "*.jpg", false));
        assert!(matches_pattern("foto.png", "foto", false));
        assert!(!matches_pattern("foto.png", "fogo", false));
        assert!(matches_pattern("foto.png", "foto*", false));
    }

    #[test]
    fn case_and_diacritics_follow_options() {
        assert!(matches_pattern("Informe.TXT", "informe.txt", false));
        assert!(!matches_pattern("Informe.TXT", "informe.txt", true));
        assert!(matches_pattern("Informe.TXT", "Informe.TXT", true));
        assert!(matches_pattern("España.txt", "espana", false));
        assert!(!matches_pattern("España.txt", "espana", true));
        assert!(matches_pattern("España.txt", "España", true));
    }

    #[test]
    fn matching_indices_preserve_visible_order() {
        let names = ["Alfa.txt", "beta.png", "Albatros.txt", "gamma.txt"];
        assert_eq!(matching_indices(&names, "*.txt", false), vec![0, 2, 3]);
        assert_eq!(matching_indices(&names, "alb", false), vec![0, 2]);
        assert_eq!(matching_indices(&names, "ALB", true), vec![]);
        assert_eq!(matching_indices(&names, "Beta", true), vec![1]);
        assert!(matching_indices(&names, "", false).is_empty());
    }
}
