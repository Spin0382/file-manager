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
    fn substring_and_wildcard_rules_match_thunar() {
        assert!(matches_pattern("Alfa.txt", "lf", false));
        assert!(matches_pattern("Albatros.txt", "alb", false));
        assert!(matches_pattern("Alfa.txt", "*.txt", false));
        assert!(!matches_pattern("beta.png", "*.txt", false));
        assert!(!matches_pattern("Alfa.txt", "ALB", true));
        assert!(matches_pattern("Beta.png", "Beta", true));
        assert!(!matches_pattern("beta.png", "Beta", true));
    }
}
