use crate::fs;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

pub fn templates_dir() -> Option<PathBuf> {
    let home = crate::places::home_dir();
    let xdg_templates = std::env::var_os("XDG_TEMPLATES_DIR");
    let xdg_config = std::env::var_os("XDG_CONFIG_HOME");
    templates_dir_from(
        xdg_templates.as_ref().map(|value| value.as_os_str()),
        xdg_config.as_ref().map(|value| value.as_os_str()),
        &home,
    )
}

pub fn templates_dir_from(
    xdg_templates: Option<&std::ffi::OsStr>,
    xdg_config: Option<&std::ffi::OsStr>,
    home: &Path,
) -> Option<PathBuf> {
    if let Some(value) = xdg_templates
        && !value.is_empty()
    {
        let candidate = expand_home(&value.to_string_lossy(), home);
        return candidate.is_dir().then_some(candidate);
    }
    let config_dir = xdg_config
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let user_dirs = config_dir.join("user-dirs.dirs");
    if let Ok(content) = std::fs::read_to_string(&user_dirs)
        && let Some(candidate) = parse_user_dirs_templates(&content, home)
        && candidate.is_dir()
    {
        return Some(candidate);
    }
    for name in ["Plantillas", "Templates"] {
        let candidate = home.join(name);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn expand_home(raw: &str, home: &Path) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home.join(rest);
    }
    PathBuf::from(trimmed)
}

fn parse_user_dirs_templates(content: &str, home: &Path) -> Option<PathBuf> {
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "XDG_TEMPLATES_DIR" {
            continue;
        }
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            return None;
        }
        if value == "$HOME" {
            return Some(home.to_path_buf());
        }
        if let Some(rest) = value.strip_prefix("$HOME/") {
            return Some(home.join(rest));
        }
        if value == "~" {
            return Some(home.to_path_buf());
        }
        if let Some(rest) = value.strip_prefix("~/") {
            return Some(home.join(rest));
        }
        return Some(PathBuf::from(value));
    }
    None
}

pub fn list_templates(dir: &Path) -> Vec<TemplateEntry> {
    let Ok(reader) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in reader.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let path = item.path();
        let is_dir = std::fs::metadata(&path)
            .map(|meta| meta.is_dir())
            .unwrap_or(false);
        entries.push(TemplateEntry { name, path, is_dir });
    }
    entries.sort_by(|a, b| fs::natural_cmp(&a.name, &b.name));
    entries
}

pub fn unique_destination(dir: &Path, name: &str, is_dir: bool) -> PathBuf {
    let first = dir.join(name);
    if std::fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = if is_dir {
        (name.to_string(), None)
    } else {
        match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
                (stem.to_string(), Some(ext.to_string()))
            }
            _ => (name.to_string(), None),
        }
    };
    for index in 2..10000u32 {
        let candidate_name = match &ext {
            Some(ext) => format!("{stem} ({index}).{ext}"),
            None => format!("{stem} ({index})"),
        };
        let candidate = dir.join(candidate_name);
        if std::fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    dir.join(name)
}

pub fn copy_template(template: &Path, dest: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(template)
        .map_err(|error| format!("No se pudo leer la plantilla: {error}"))?;
    if meta.is_dir() {
        copy_dir(template, dest)
    } else {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("No se pudo crear la carpeta de destino: {error}"))?;
        }
        std::fs::copy(template, dest)
            .map(|_| ())
            .map_err(|error| format!("No se pudo copiar la plantilla: {error}"))
    }
}

fn copy_dir(source: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest)
        .map_err(|error| format!("No se pudo crear la carpeta de destino: {error}"))?;
    let reader = std::fs::read_dir(source)
        .map_err(|error| format!("No se pudo leer la carpeta de la plantilla: {error}"))?;
    for item in reader {
        let item = item.map_err(|error| format!("No se pudo leer la plantilla: {error}"))?;
        let name = item.file_name();
        let source_path = item.path();
        let dest_path = dest.join(&name);
        let meta = std::fs::metadata(&source_path)
            .map_err(|error| format!("No se pudo leer la plantilla: {error}"))?;
        if meta.is_dir() {
            copy_dir(&source_path, &dest_path)?;
        } else {
            std::fs::copy(&source_path, &dest_path)
                .map_err(|error| format!("No se pudo copiar la plantilla: {error}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs as stdfs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-templates-{tag}-{}", std::process::id()));
        let _ = stdfs::remove_dir_all(&dir);
        stdfs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolves_env_user_dirs_and_fallback_templates_dir() {
        let root = temp_dir("resolve");
        let env_dir = root.join("env_templates");
        let plantillas = root.join("Plantillas");
        let templates = root.join("Templates");
        stdfs::create_dir_all(&env_dir).unwrap();
        stdfs::create_dir_all(&plantillas).unwrap();
        stdfs::create_dir_all(&templates).unwrap();

        let xdg = OsString::from(env_dir.to_string_lossy().to_string());
        assert_eq!(
            templates_dir_from(Some(&xdg), None, &root),
            Some(env_dir.clone())
        );

        let config = root.join("config");
        stdfs::create_dir_all(&config).unwrap();
        stdfs::write(
            config.join("user-dirs.dirs"),
            "XDG_DOCUMENTS_DIR=\"$HOME/Documentos\"\nXDG_TEMPLATES_DIR=\"$HOME/Plantillas\"\n",
        )
        .unwrap();
        let cfg = OsString::from(config.to_string_lossy().to_string());
        assert_eq!(
            templates_dir_from(None, Some(&cfg), &root),
            Some(plantillas.clone())
        );

        stdfs::remove_dir_all(&plantillas).unwrap();
        assert_eq!(
            templates_dir_from(None, Some(&cfg), &root),
            Some(templates.clone())
        );
        stdfs::remove_dir_all(&templates).unwrap();
        assert_eq!(templates_dir_from(None, Some(&cfg), &root), None);
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn lists_sorted_templates_and_skips_hidden() {
        let root = temp_dir("list");
        stdfs::write(root.join("zeta.txt"), b"z").unwrap();
        stdfs::write(root.join("Alfa.txt"), b"a").unwrap();
        stdfs::create_dir_all(root.join("Carpeta")).unwrap();
        stdfs::write(root.join(".oculta.txt"), b"h").unwrap();
        let entries = list_templates(&root);
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["Alfa.txt", "Carpeta", "zeta.txt"]);
        assert!(entries[1].is_dir);
        assert!(!entries[0].is_dir);
        assert!(list_templates(&root.join("missing")).is_empty());
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn unique_destination_avoids_overwriting() {
        let root = temp_dir("unique");
        let dest = unique_destination(&root, "informe.txt", false);
        assert_eq!(dest, root.join("informe.txt"));
        stdfs::write(root.join("informe.txt"), b"1").unwrap();
        assert_eq!(
            unique_destination(&root, "informe.txt", false),
            root.join("informe (2).txt")
        );
        stdfs::write(root.join("informe (2).txt"), b"2").unwrap();
        assert_eq!(
            unique_destination(&root, "informe.txt", false),
            root.join("informe (3).txt")
        );
        stdfs::create_dir_all(root.join("Proyecto")).unwrap();
        assert_eq!(
            unique_destination(&root, "Proyecto", true),
            root.join("Proyecto (2)")
        );
        assert_eq!(
            unique_destination(&root, "LEEME", false),
            root.join("LEEME")
        );
        stdfs::write(root.join("LEEME"), b"x").unwrap();
        assert_eq!(
            unique_destination(&root, "LEEME", false),
            root.join("LEEME (2)")
        );
        let _ = stdfs::remove_dir_all(&root);
    }

    #[test]
    fn copies_files_and_directories_recursively() {
        let root = temp_dir("copy");
        let source = root.join("origen");
        stdfs::create_dir_all(source.join("sub")).unwrap();
        stdfs::write(source.join("nota.txt"), b"hola").unwrap();
        stdfs::write(source.join("sub/dato.txt"), b"dato").unwrap();
        let dest_dir = root.join("destino");
        stdfs::create_dir_all(&dest_dir).unwrap();

        let dest_file = dest_dir.join("copia.txt");
        copy_template(&source.join("nota.txt"), &dest_file).unwrap();
        assert_eq!(stdfs::read(&dest_file).unwrap(), b"hola");

        let dest_folder = dest_dir.join("Proyecto");
        copy_template(&source, &dest_folder).unwrap();
        assert_eq!(stdfs::read(dest_folder.join("nota.txt")).unwrap(), b"hola");
        assert_eq!(
            stdfs::read(dest_folder.join("sub/dato.txt")).unwrap(),
            b"dato"
        );
        assert!(copy_template(&root.join("no-existe"), &dest_dir.join("x")).is_err());
        let _ = stdfs::remove_dir_all(&root);
    }
}
