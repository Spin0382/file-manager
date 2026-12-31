use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const DEFAULT_TEMPLATE: &str = "{nombre} ({n})";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameItem {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamePreviewRow {
    pub source: PathBuf,
    pub old_name: String,
    pub new_name: String,
    pub changed: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamePreview {
    pub rows: Vec<RenamePreviewRow>,
    pub template_error: Option<String>,
    pub valid_count: usize,
    pub can_apply: bool,
}

fn split_name(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (name, "");
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, ext),
        _ => (name, ""),
    }
}

fn parse_counter_width(spec: &str) -> Result<usize, String> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Ok(1);
    }
    let digits = spec.strip_prefix('0').unwrap_or(spec);
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(format!("Formato de contador no válido: {{{spec}}}"));
    }
    let width = digits
        .parse::<usize>()
        .map_err(|_| format!("Formato de contador no válido: {{{spec}}}"))?;
    if width == 0 || width > 12 {
        return Err("El ancho del contador debe estar entre 1 y 12".into());
    }
    Ok(width)
}

pub fn render_name(item: &RenameItem, template: &str, index: usize) -> Result<String, String> {
    let (stem, ext) = split_name(&item.name, item.is_dir);
    let mut out = String::new();
    let mut used_ext = false;
    let mut used_full = false;
    let mut i = 0usize;
    while i < template.len() {
        let rest = &template[i..];
        if rest.starts_with("{{") {
            out.push('{');
            i += 2;
            continue;
        }
        if rest.starts_with("}}") {
            out.push('}');
            i += 2;
            continue;
        }
        if let Some(after) = rest.strip_prefix('{') {
            let Some(close) = after.find('}') else {
                return Err("Falta cerrar una llave «}» en la plantilla".into());
            };
            let token = after[..close].trim();
            let lower = token.to_lowercase();
            if lower == "nombre" || lower == "name" {
                out.push_str(stem);
            } else if lower == "completo" || lower == "full" || lower == "nombre completo" {
                out.push_str(&item.name);
                used_full = true;
            } else if lower == "ext" || lower == "extension" || lower == "extensión" {
                out.push_str(ext);
                used_ext = true;
            } else if lower == "n"
                || lower == "num"
                || lower == "numero"
                || lower == "número"
                || lower.starts_with("n:")
            {
                let width = if let Some(spec) = lower.strip_prefix("n:") {
                    parse_counter_width(spec)?
                } else {
                    1
                };
                out.push_str(&format!("{:0width$}", index + 1, width = width));
            } else {
                return Err(format!("Token desconocido en la plantilla: {{{token}}}"));
            }
            i += 1 + close + 1;
            continue;
        }
        let ch = rest.chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    if !used_ext && !used_full && !ext.is_empty() {
        out.push('.');
        out.push_str(ext);
    }
    Ok(out)
}

pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("El nombre no puede estar vacío".into());
    }
    if name == "." || name == ".." {
        return Err("Nombre no válido".into());
    }
    if name.contains('/') {
        return Err("El nombre no puede contener «/»".into());
    }
    if name.contains('\0') {
        return Err("El nombre contiene un carácter no válido".into());
    }
    if name.len() > 255 {
        return Err("El nombre es demasiado largo".into());
    }
    Ok(())
}

pub fn build_preview(items: &[RenameItem], template: &str) -> RenamePreview {
    if template.trim().is_empty() {
        return RenamePreview {
            rows: items
                .iter()
                .map(|item| RenamePreviewRow {
                    source: item.path.clone(),
                    old_name: item.name.clone(),
                    new_name: String::new(),
                    changed: false,
                    error: None,
                })
                .collect(),
            template_error: Some("Escribe una plantilla para renombrar".into()),
            valid_count: 0,
            can_apply: false,
        };
    }
    let mut rows: Vec<RenamePreviewRow> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match render_name(item, template, index) {
            Ok(new_name) => {
                let error = validate_name(&new_name).err();
                let changed = new_name != item.name;
                rows.push(RenamePreviewRow {
                    source: item.path.clone(),
                    old_name: item.name.clone(),
                    new_name,
                    changed,
                    error,
                });
            }
            Err(error) => rows.push(RenamePreviewRow {
                source: item.path.clone(),
                old_name: item.name.clone(),
                new_name: String::new(),
                changed: false,
                error: Some(error),
            }),
        }
    }
    let mut counts: HashMap<String, Vec<usize>> = HashMap::new();
    for (ix, row) in rows.iter().enumerate() {
        if row.error.is_none() && !row.new_name.is_empty() {
            counts.entry(row.new_name.clone()).or_default().push(ix);
        }
    }
    for group in counts.values() {
        if group.len() > 1 {
            for &ix in group {
                if rows[ix].error.is_none() {
                    rows[ix].error = Some("Nombre duplicado en la lista".into());
                }
            }
        }
    }
    let moving: HashSet<PathBuf> = rows
        .iter()
        .filter(|row| row.error.is_none() && row.changed)
        .map(|row| row.source.clone())
        .collect();
    for row in rows.iter_mut() {
        if row.error.is_some() || !row.changed {
            continue;
        }
        let Some(parent) = row.source.parent() else {
            continue;
        };
        let dest = parent.join(&row.new_name);
        if dest == row.source {
            continue;
        }
        if std::fs::symlink_metadata(&dest).is_ok() && !moving.contains(&dest) {
            row.error = Some("Ya existe un elemento con ese nombre".into());
        }
    }
    let valid_count = rows
        .iter()
        .filter(|row| row.error.is_none() && row.changed)
        .count();
    let has_errors = rows.iter().any(|row| row.error.is_some());
    RenamePreview {
        rows,
        template_error: None,
        valid_count,
        can_apply: valid_count > 0 && !has_errors,
    }
}

fn temp_path_for(source: &Path, index: usize) -> PathBuf {
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    for attempt in 0..1000u32 {
        let candidate = parent.join(format!(
            ".fm-bulk-{}-{}-{}-{}",
            std::process::id(),
            nanos,
            index,
            attempt
        ));
        if std::fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    parent.join(format!(".fm-bulk-{}-{}", std::process::id(), index))
}

pub fn apply_renames(rows: &[RenamePreviewRow]) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let changes: Vec<&RenamePreviewRow> = rows
        .iter()
        .filter(|row| row.changed && row.error.is_none())
        .collect();
    if changes.is_empty() {
        return Err("No hay cambios que aplicar".into());
    }
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::with_capacity(changes.len());
    for (index, row) in changes.iter().enumerate() {
        let parent = row.source.parent().unwrap_or_else(|| Path::new("."));
        let dest = parent.join(&row.new_name);
        staged.push((row.source.clone(), temp_path_for(&row.source, index), dest));
    }
    let mut moved: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    for (source, temp, dest) in staged {
        match std::fs::rename(&source, &temp) {
            Ok(()) => moved.push((source, temp, dest)),
            Err(error) => {
                for (done_source, done_temp, _) in moved.iter().rev() {
                    let _ = std::fs::rename(done_temp, done_source);
                }
                return Err(format!(
                    "No se pudo renombrar «{}»: {error}",
                    source.display()
                ));
            }
        }
    }
    let mut finalized: Vec<(PathBuf, PathBuf)> = Vec::new();
    for index in 0..moved.len() {
        let (source, temp, dest) = moved[index].clone();
        match std::fs::rename(&temp, &dest) {
            Ok(()) => finalized.push((source, dest)),
            Err(error) => {
                let _ = std::fs::rename(&temp, &source);
                for (done_source, done_dest) in finalized.iter().rev() {
                    let _ = std::fs::rename(done_dest, done_source);
                }
                for (rest_source, rest_temp, _) in moved[index + 1..].iter() {
                    let _ = std::fs::rename(rest_temp, rest_source);
                }
                return Err(format!(
                    "No se pudo renombrar «{}» a «{}»: {error}",
                    source.display(),
                    dest.display()
                ));
            }
        }
    }
    Ok(finalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs as stdfs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-bulk-{tag}-{}", std::process::id()));
        let _ = stdfs::remove_dir_all(&dir);
        stdfs::create_dir_all(&dir).unwrap();
        dir
    }

    fn item(path: PathBuf, name: &str, is_dir: bool) -> RenameItem {
        RenameItem {
            path,
            name: name.into(),
            is_dir,
        }
    }

    #[test]
    fn renders_tokens_and_preserves_extension_by_default() {
        let file = item(PathBuf::from("/tmp/foto.png"), "foto.png", false);
        assert_eq!(
            render_name(&file, "{nombre} ({n})", 0).unwrap(),
            "foto (1).png"
        );
        assert_eq!(
            render_name(&file, "{nombre} ({n})", 11).unwrap(),
            "foto (12).png"
        );
        assert_eq!(
            render_name(&file, "{nombre}_{n:03}{ext}", 0).unwrap(),
            "foto_001png"
        );
        assert_eq!(render_name(&file, "{nombre}.{ext}", 4).unwrap(), "foto.png");
        assert_eq!(render_name(&file, "{completo}", 0).unwrap(), "foto.png");
        assert_eq!(
            render_name(&file, "{{literal}} {n}", 0).unwrap(),
            "{literal} 1.png"
        );

        let dir = item(PathBuf::from("/tmp/Carpeta.vieja"), "Carpeta.vieja", true);
        assert_eq!(
            render_name(&dir, "{nombre} {n}", 0).unwrap(),
            "Carpeta.vieja 1"
        );
        assert_eq!(
            render_name(&dir, "{nombre} {n}", 0).unwrap(),
            "Carpeta.vieja 1"
        );

        let no_ext = item(PathBuf::from("/tmp/LEEME"), "LEEME", false);
        assert_eq!(render_name(&no_ext, "{nombre}_{n}", 0).unwrap(), "LEEME_1");
        assert!(render_name(&file, "{desconocido}", 0).is_err());
        assert!(render_name(&file, "{nombre", 0).is_err());
        assert!(render_name(&file, "{n:xx}", 0).is_err());
    }

    #[test]
    fn preview_validates_duplicates_conflicts_and_unchanged() {
        let root = temp_dir("preview");
        let a = root.join("a.txt");
        let b = root.join("b.txt");
        stdfs::write(&a, b"a").unwrap();
        stdfs::write(&b, b"b").unwrap();
        let items = vec![
            item(a.clone(), "a.txt", false),
            item(b.clone(), "b.txt", false),
        ];

        let preview = build_preview(&items, "{nombre}_{n}");
        assert!(preview.template_error.is_none());
        assert_eq!(preview.valid_count, 2);
        assert!(preview.can_apply);
        assert_eq!(preview.rows[0].new_name, "a_1.txt");
        assert_eq!(preview.rows[1].new_name, "b_2.txt");

        let preview = build_preview(&items, "{nombre}");
        assert_eq!(preview.valid_count, 0);
        assert!(!preview.can_apply);
        assert!(preview.rows.iter().all(|row| !row.changed));

        let preview = build_preview(&items, "mismo");
        assert!(!preview.can_apply);
        assert!(preview.rows.iter().all(|row| row.error.is_some()));

        stdfs::write(root.join("a_1.txt"), b"x").unwrap();
        let preview = build_preview(&items, "{nombre}_{n}");
        assert!(!preview.can_apply);
        assert_eq!(
            preview.rows[0].error.as_deref(),
            Some("Ya existe un elemento con ese nombre")
        );

        let preview = build_preview(&items, "");
        assert!(preview.template_error.is_some());
        assert!(!preview.can_apply);
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn applies_renames_and_swaps_safely() {
        let root = temp_dir("apply");
        let a = root.join("a.txt");
        let b = root.join("b.txt");
        stdfs::write(&a, b"a").unwrap();
        stdfs::write(&b, b"b").unwrap();
        let items = vec![
            item(a.clone(), "a.txt", false),
            item(b.clone(), "b.txt", false),
        ];
        let preview = build_preview(&items, "{nombre}_{n}");
        let pairs = apply_renames(&preview.rows).unwrap();
        assert_eq!(pairs.len(), 2);
        assert!(!a.exists() && !b.exists());
        assert_eq!(stdfs::read(root.join("a_1.txt")).unwrap(), b"a");
        assert_eq!(stdfs::read(root.join("b_2.txt")).unwrap(), b"b");

        let swap_rows = vec![
            RenamePreviewRow {
                source: root.join("a_1.txt"),
                old_name: "a_1.txt".into(),
                new_name: "b_2.txt".into(),
                changed: true,
                error: None,
            },
            RenamePreviewRow {
                source: root.join("b_2.txt"),
                old_name: "b_2.txt".into(),
                new_name: "a_1.txt".into(),
                changed: true,
                error: None,
            },
        ];
        let pairs = apply_renames(&swap_rows).unwrap();
        assert_eq!(pairs.len(), 2);
        assert_eq!(stdfs::read(root.join("a_1.txt")).unwrap(), b"b");
        assert_eq!(stdfs::read(root.join("b_2.txt")).unwrap(), b"a");

        assert!(apply_renames(&[]).is_err());
        let _ = stdfs::remove_dir_all(&root);
    }
}
