use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const APP_DESKTOP: &str = "file-manager.desktop";
pub const DIRECTORY_MIME: &str = "inode/directory";
const DEFAULT_SECTION: &str = "[Default Applications]";
const ADDED_SECTION: &str = "[Added Associations]";
const XFCE_HELPER_NAME: &str = "file-manager";
const XFCE_HELPER_DESKTOP: &str = "file-manager.desktop";
const XFCE_HELPER_BACKUP: &str = "xfce-helper";
const FDO_SERVICE: &str = "org.freedesktop.FileManager1.service";
const XFCE_SERVICE: &str = "org.xfce.FileManager.service";
const PORTAL_BACKEND_NAME: &str = "org.freedesktop.impl.portal.desktop.filemanager";
const PORTAL_SERVICE: &str = "org.freedesktop.impl.portal.desktop.filemanager.service";
const PORTAL_FILE: &str = "filemanager.portal";
const PORTALS_CONF: &str = "portals.conf";
const PORTAL_FILE_CHOOSER_KEY: &str = "org.freedesktop.impl.portal.FileChooser";

pub trait Runner {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, String>;
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, String> {
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|error| format!("no se pudo ejecutar {program}: {error}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.is_empty() {
                Err(format!("{program} terminó con {}", output.status))
            } else {
                Err(format!("{program}: {stderr}"))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XdgEnv {
    pub config_home: PathBuf,
    pub data_home: PathBuf,
    pub config_dirs: Vec<PathBuf>,
    pub data_dirs: Vec<PathBuf>,
}

impl XdgEnv {
    pub fn from_env() -> Self {
        Self {
            config_home: xdg_home("XDG_CONFIG_HOME", ".config"),
            data_home: xdg_home("XDG_DATA_HOME", ".local/share"),
            config_dirs: xdg_dirs("XDG_CONFIG_DIRS", "/etc/xdg"),
            data_dirs: xdg_dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        }
    }

    pub fn desktop_entry_path(&self) -> PathBuf {
        self.data_home.join("applications").join(APP_DESKTOP)
    }

    pub fn mimeapps_path(&self) -> PathBuf {
        self.config_home.join("mimeapps.list")
    }

    pub fn xfce_helper_path(&self) -> PathBuf {
        self.data_home
            .join("xfce4")
            .join("helpers")
            .join(XFCE_HELPER_DESKTOP)
    }

    pub fn xfce_helpers_rc_path(&self) -> PathBuf {
        self.config_home.join("xfce4").join("helpers.rc")
    }

    pub fn dbus_services_dir(&self) -> PathBuf {
        self.data_home.join("dbus-1").join("services")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.config_home
            .join("file-manager")
            .join("defaults-backup")
    }

    pub fn portal_service_path(&self) -> PathBuf {
        self.dbus_services_dir().join(PORTAL_SERVICE)
    }

    pub fn portal_file_path(&self) -> PathBuf {
        self.data_home
            .join("xdg-desktop-portal")
            .join("portals")
            .join(PORTAL_FILE)
    }

    pub fn portals_conf_path(&self) -> PathBuf {
        self.config_home
            .join("xdg-desktop-portal")
            .join(PORTALS_CONF)
    }

    fn portal_base_content(&self) -> Option<String> {
        for dir in &self.config_dirs {
            for name in ["xfce-portals.conf", "portals.conf"] {
                if let Ok(content) =
                    std::fs::read_to_string(dir.join("xdg-desktop-portal").join(name))
                {
                    return Some(content);
                }
            }
        }
        for dir in &self.data_dirs {
            for name in ["xfce-portals.conf", "portals.conf"] {
                if let Ok(content) =
                    std::fs::read_to_string(dir.join("xdg-desktop-portal").join(name))
                {
                    return Some(content);
                }
            }
        }
        None
    }
}

fn xdg_home(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| crate::places::home_dir().join(fallback))
}

fn xdg_dirs(variable: &str, fallback: &str) -> Vec<PathBuf> {
    let raw = std::env::var(variable).unwrap_or_else(|_| fallback.to_string());
    raw.split(':')
        .filter(|entry| entry.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

pub fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Explorador de archivos\nComment=Explorador de archivos al estilo de Windows 11\nExec={} %U\nIcon=system-file-manager\nTerminal=false\nCategories=System;Core;GTK;FileTools;FileManager;\nMimeType=inode/directory;\nStartupNotify=true\n",
        quote_exec_arg(&exe.to_string_lossy())
    )
}

pub fn xfce_helper_entry(exe: &Path) -> String {
    let command = quote_exec_arg(&exe.to_string_lossy());
    format!(
        "[Desktop Entry]\nVersion=1.0\nIcon=system-file-manager\nType=X-XFCE-Helper\nName=Explorador de archivos\nStartupNotify=true\nX-XFCE-Binaries=file-manager;\nX-XFCE-Category=FileManager\nX-XFCE-Commands={command};\nX-XFCE-CommandsWithParameter={command} \"%s\";\n"
    )
}

pub fn dbus_service_entry(name: &str, exe: &Path) -> String {
    let args = if name == PORTAL_BACKEND_NAME {
        " --portal-backend"
    } else {
        ""
    };
    format!(
        "[D-BUS Service]\nName={name}\nExec={}{args}\n",
        quote_exec_arg(&exe.to_string_lossy())
    )
}

pub fn portal_file_entry() -> String {
    format!(
        "[portal]\nDBusName={PORTAL_BACKEND_NAME}\nInterfaces=org.freedesktop.impl.portal.FileChooser\n"
    )
}

pub fn update_portals_conf(content: Option<&str>) -> String {
    let base = content.unwrap_or("[preferred]\ndefault=gtk;\n");
    let mut lines: Vec<String> = base.lines().map(str::to_string).collect();
    let mut preferred_start = None;
    let mut preferred_end = lines.len();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if preferred_start.is_some() {
                preferred_end = index;
                break;
            }
            if trimmed.eq_ignore_ascii_case("[preferred]") {
                preferred_start = Some(index);
            }
        }
    }
    match preferred_start {
        None => {
            if !lines.is_empty() && !lines.last().is_some_and(|line| line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[preferred]".into());
            lines.push(format!("{PORTAL_FILE_CHOOSER_KEY}=filemanager;gtk;"));
        }
        Some(start) => {
            let existing = (start + 1..preferred_end).find_map(|index| {
                lines[index]
                    .split_once('=')
                    .filter(|(key, _)| key.trim() == PORTAL_FILE_CHOOSER_KEY)
                    .map(|(_, value)| (index, value.trim().to_string()))
            });
            if let Some((index, value)) = existing {
                let mut entries: Vec<&str> = value
                    .split(';')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty() && *entry != "filemanager")
                    .collect();
                entries.insert(0, "filemanager");
                if entries.len() == 1 && !entries.contains(&"gtk") {
                    entries.push("gtk");
                }
                lines[index] = format!("{PORTAL_FILE_CHOOSER_KEY}={};", entries.join(";"));
            } else {
                lines.insert(
                    preferred_end,
                    format!("{PORTAL_FILE_CHOOSER_KEY}=filemanager;gtk;"),
                );
            }
        }
    }
    let mut result = lines.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

fn portal_conf_has_filemanager(content: &str) -> bool {
    let mut in_preferred = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_preferred = trimmed.eq_ignore_ascii_case("[preferred]");
            continue;
        }
        if !in_preferred {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=')
            && key.trim() == PORTAL_FILE_CHOOSER_KEY
        {
            return value
                .split(';')
                .map(str::trim)
                .next()
                .is_some_and(|entry| entry == "filemanager");
        }
    }
    false
}

pub fn portal_registration_current(env: &XdgEnv, exe: &Path) -> bool {
    let service_ok = std::fs::read_to_string(env.portal_service_path())
        .ok()
        .as_deref()
        == Some(dbus_service_entry(PORTAL_BACKEND_NAME, exe).as_str());
    let portal_ok = std::fs::read_to_string(env.portal_file_path())
        .ok()
        .as_deref()
        == Some(portal_file_entry().as_str());
    let conf_ok = std::fs::read_to_string(env.portals_conf_path())
        .ok()
        .is_some_and(|content| portal_conf_has_filemanager(&content));
    service_ok && portal_ok && conf_ok
}

pub fn reload_desktop_portal() {
    let _ = Command::new("systemctl")
        .args(["--user", "restart", "xdg-desktop-portal.service"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn helpers_file_manager(content: &str) -> Option<String> {
    content.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "FileManager").then(|| value.trim().to_string())
    })
}

pub fn update_helpers_rc(content: &str, file_manager: Option<&str>) -> String {
    let mut lines: Vec<String> = content
        .lines()
        .filter(|line| {
            line.split_once('=')
                .is_none_or(|(key, _)| key.trim() != "FileManager")
        })
        .map(str::to_string)
        .collect();
    if let Some(value) = file_manager.filter(|value| !value.is_empty()) {
        lines.push(format!("FileManager={value}"));
    }
    if lines.is_empty() {
        return String::new();
    }
    let mut result = lines.join("\n");
    result.push('\n');
    result
}

fn quote_exec_arg(arg: &str) -> String {
    // xdg-mime 1.1.3 checks the first Exec word with `which`, so quote only when required.
    let needs_quotes = arg.is_empty()
        || arg.chars().any(|ch| {
            matches!(
                ch,
                ' ' | '\t'
                    | '\n'
                    | '"'
                    | '\''
                    | '\\'
                    | '>'
                    | '<'
                    | '~'
                    | '|'
                    | '&'
                    | ';'
                    | '$'
                    | '*'
                    | '?'
                    | '#'
                    | '('
                    | ')'
                    | '`'
            )
        });
    let mut quoted = String::with_capacity(arg.len() + 2);
    if needs_quotes {
        quoted.push('"');
    }
    for ch in arg.chars() {
        match ch {
            '\\' if needs_quotes => quoted.push_str(r"\\\\"),
            '"' if needs_quotes => quoted.push_str(r#"\\""#),
            '$' if needs_quotes => quoted.push_str(r"\\$"),
            '`' if needs_quotes => quoted.push_str(r"\\`"),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    if needs_quotes {
        quoted.push('"');
    }
    quoted
}

pub fn remove_association(content: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_section = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == DEFAULT_SECTION || trimmed == ADDED_SECTION;
            lines.push(line.to_string());
            continue;
        }
        if in_section
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == DIRECTORY_MIME
        {
            let tokens: Vec<&str> = value.split(';').collect();
            if tokens.iter().any(|token| token.trim() == APP_DESKTOP) {
                let kept: Vec<&str> = tokens
                    .into_iter()
                    .filter(|token| token.trim() != APP_DESKTOP)
                    .collect();
                if kept.iter().all(|token| token.is_empty()) {
                    continue;
                }
                lines.push(format!("{key}={}", kept.join(";")));
                continue;
            }
        }
        lines.push(line.to_string());
    }
    let mut result = lines.join("\n");
    if content.ends_with('\n') && !content.is_empty() {
        result.push('\n');
    }
    result
}

pub fn current_exe_path() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("no se pudo obtener la ruta del ejecutable: {error}"))?;
    if exe.is_absolute() {
        Ok(exe)
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&exe))
            .map_err(|error| format!("no se pudo obtener la ruta del ejecutable: {error}"))
    }
}

pub fn is_default(runner: &dyn Runner) -> Option<bool> {
    query_default(runner)
        .ok()
        .map(|current| current == APP_DESKTOP)
}

pub fn enable(
    runner: &dyn Runner,
    env: &XdgEnv,
    exe: &Path,
    previous: &str,
) -> Result<String, String> {
    let current = query_default(runner)?;
    let previous = if previous == APP_DESKTOP {
        ""
    } else {
        previous
    };
    let new_previous = if current == APP_DESKTOP {
        previous.to_string()
    } else {
        current
    };
    write_desktop_entry(env, exe)?;
    if let Err(error) = write_xfce_defaults(env, exe)
        .and_then(|()| write_dbus_services(env, exe))
        .and_then(|()| write_portal_registration(env, exe))
    {
        rollback(runner, env, &new_previous);
        return Err(error);
    }
    if let Err(error) = register(runner, APP_DESKTOP) {
        rollback(runner, env, &new_previous);
        return Err(error);
    }
    match query_default(runner) {
        Ok(actual) if actual == APP_DESKTOP => Ok(new_previous),
        Ok(actual) => {
            rollback(runner, env, &new_previous);
            if actual.is_empty() {
                Err(format!("xdg-mime no devolvió {APP_DESKTOP}"))
            } else {
                Err(format!(
                    "xdg-mime devolvió «{actual}» en lugar de {APP_DESKTOP}"
                ))
            }
        }
        Err(error) => {
            rollback(runner, env, &new_previous);
            Err(error)
        }
    }
}

pub fn disable(runner: &dyn Runner, env: &XdgEnv, previous: &str) -> Result<(), String> {
    if !previous.is_empty() && previous != APP_DESKTOP {
        register(runner, previous)?;
        let actual = query_default(runner)?;
        if actual == previous {
            restore_xfce_defaults(env)?;
            restore_dbus_services(env)?;
            restore_portal_registration(env)?;
            Ok(())
        } else if actual.is_empty() {
            Err(format!("xdg-mime no restauró {previous}"))
        } else {
            Err(format!(
                "xdg-mime restauró «{actual}» en lugar de {previous}"
            ))
        }
    } else {
        remove_from_mimeapps(env)?;
        let actual = query_default(runner)?;
        if actual == APP_DESKTOP {
            Err(format!("xdg-mime sigue devolviendo {APP_DESKTOP}"))
        } else {
            restore_xfce_defaults(env)?;
            restore_dbus_services(env)?;
            restore_portal_registration(env)?;
            Ok(())
        }
    }
}

fn query_default(runner: &dyn Runner) -> Result<String, String> {
    runner
        .run("xdg-mime", &["query", "default", DIRECTORY_MIME])
        .map(|output| output.trim().to_string())
}

fn register(runner: &dyn Runner, desktop: &str) -> Result<(), String> {
    runner
        .run("xdg-mime", &["default", desktop, DIRECTORY_MIME])
        .map(|_| ())
}

fn rollback(runner: &dyn Runner, env: &XdgEnv, previous: &str) {
    if previous.is_empty() || previous == APP_DESKTOP {
        let _ = remove_from_mimeapps(env);
    } else {
        let _ = register(runner, previous);
    }
    let _ = restore_xfce_defaults(env);
    let _ = restore_dbus_services(env);
    let _ = restore_portal_registration(env);
}

fn write_file(path: &Path, content: &str, mode: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("no se pudo crear {}: {error}", parent.display()))?;
    }
    std::fs::write(path, content)
        .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|error| {
        format!(
            "no se pudieron ajustar los permisos de {}: {error}",
            path.display()
        )
    })
}

fn backup_file(env: &XdgEnv, name: &str, source: &Path) -> Result<(), String> {
    let dir = env.backup_dir();
    let marker = dir.join(format!("{name}.exists"));
    if marker.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("no se pudo crear {}: {error}", dir.display()))?;
    match std::fs::read(source) {
        Ok(bytes) => {
            std::fs::write(dir.join(name), bytes)
                .map_err(|error| format!("no se pudo respaldar {}: {error}", source.display()))?;
            std::fs::write(&marker, b"1")
                .map_err(|error| format!("no se pudo escribir {}: {error}", marker.display()))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::write(&marker, b"0")
                .map_err(|error| format!("no se pudo escribir {}: {error}", marker.display()))?;
        }
        Err(error) => {
            return Err(format!("no se pudo leer {}: {error}", source.display()));
        }
    }
    Ok(())
}

fn restore_file(env: &XdgEnv, name: &str, target: &Path) -> Result<(), String> {
    let dir = env.backup_dir();
    let marker = dir.join(format!("{name}.exists"));
    let data = dir.join(name);
    if !marker.exists() {
        return Ok(());
    }
    let existed = std::fs::read_to_string(&marker)
        .map(|value| value.trim() == "1")
        .unwrap_or(false);
    if existed {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("no se pudo crear {}: {error}", parent.display()))?;
        }
        std::fs::copy(&data, target)
            .map_err(|error| format!("no se pudo restaurar {}: {error}", target.display()))?;
    } else if let Err(error) = std::fs::remove_file(target)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(format!("no se pudo quitar {}: {error}", target.display()));
    }
    let _ = std::fs::remove_file(&marker);
    let _ = std::fs::remove_file(&data);
    Ok(())
}

fn backup_xfce_helper(env: &XdgEnv) -> Result<(), String> {
    let dir = env.backup_dir();
    let marker = dir.join(format!("{XFCE_HELPER_BACKUP}.present"));
    if marker.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("no se pudo crear {}: {error}", dir.display()))?;
    let rc = std::fs::read_to_string(env.xfce_helpers_rc_path()).unwrap_or_default();
    match helpers_file_manager(&rc) {
        Some(value) => {
            std::fs::write(dir.join(format!("{XFCE_HELPER_BACKUP}.value")), value)
                .map_err(|error| format!("no se pudo respaldar helpers.rc: {error}"))?;
            std::fs::write(&marker, b"1")
                .map_err(|error| format!("no se pudo escribir {}: {error}", marker.display()))?;
        }
        None => {
            std::fs::write(&marker, b"0")
                .map_err(|error| format!("no se pudo escribir {}: {error}", marker.display()))?;
        }
    }
    Ok(())
}

fn restore_xfce_helper(env: &XdgEnv) -> Result<(), String> {
    let dir = env.backup_dir();
    let marker = dir.join(format!("{XFCE_HELPER_BACKUP}.present"));
    let value_path = dir.join(format!("{XFCE_HELPER_BACKUP}.value"));
    let rc_path = env.xfce_helpers_rc_path();
    let current = std::fs::read_to_string(&rc_path).unwrap_or_default();
    let previous = if marker.exists() {
        let existed = std::fs::read_to_string(&marker)
            .map(|value| value.trim() == "1")
            .unwrap_or(false);
        existed
            .then(|| std::fs::read_to_string(&value_path).unwrap_or_default())
            .map(|value| value.trim().to_string())
    } else if helpers_file_manager(&current).as_deref() == Some(XFCE_HELPER_NAME) {
        None
    } else {
        return Ok(());
    };
    if marker.exists() || helpers_file_manager(&current).as_deref() == Some(XFCE_HELPER_NAME) {
        let updated = update_helpers_rc(&current, previous.as_deref());
        if updated != current {
            if updated.is_empty() {
                let _ = std::fs::remove_file(&rc_path);
            } else {
                write_file(&rc_path, &updated, 0o644)?;
            }
        }
    }
    let _ = std::fs::remove_file(&marker);
    let _ = std::fs::remove_file(&value_path);
    Ok(())
}

fn write_xfce_defaults(env: &XdgEnv, exe: &Path) -> Result<(), String> {
    backup_xfce_helper(env)?;
    backup_file(env, "xfce-helper.desktop", &env.xfce_helper_path())?;
    write_file(&env.xfce_helper_path(), &xfce_helper_entry(exe), 0o644)?;
    let rc_path = env.xfce_helpers_rc_path();
    let current = std::fs::read_to_string(&rc_path).unwrap_or_default();
    let updated = update_helpers_rc(&current, Some(XFCE_HELPER_NAME));
    write_file(&rc_path, &updated, 0o644)?;
    Ok(())
}

fn restore_xfce_defaults(env: &XdgEnv) -> Result<(), String> {
    restore_xfce_helper(env)?;
    restore_file(env, "xfce-helper.desktop", &env.xfce_helper_path())?;
    Ok(())
}

fn write_dbus_services(env: &XdgEnv, exe: &Path) -> Result<(), String> {
    let dir = env.dbus_services_dir();
    for (service, file) in [
        ("org.freedesktop.FileManager1", FDO_SERVICE),
        ("org.xfce.FileManager", XFCE_SERVICE),
    ] {
        let path = dir.join(file);
        backup_file(env, file, &path)?;
        write_file(&path, &dbus_service_entry(service, exe), 0o644)?;
    }
    Ok(())
}

fn restore_dbus_services(env: &XdgEnv) -> Result<(), String> {
    let dir = env.dbus_services_dir();
    for name in [FDO_SERVICE, XFCE_SERVICE] {
        restore_file(env, name, &dir.join(name))?;
    }
    Ok(())
}

fn write_portal_registration(env: &XdgEnv, exe: &Path) -> Result<(), String> {
    let service_path = env.portal_service_path();
    let portal_path = env.portal_file_path();
    let conf_path = env.portals_conf_path();
    backup_file(env, PORTAL_SERVICE, &service_path)?;
    backup_file(env, PORTAL_FILE, &portal_path)?;
    backup_file(env, PORTALS_CONF, &conf_path)?;
    write_file(
        &service_path,
        &dbus_service_entry(PORTAL_BACKEND_NAME, exe),
        0o644,
    )?;
    write_file(&portal_path, &portal_file_entry(), 0o644)?;
    let current = std::fs::read_to_string(&conf_path)
        .ok()
        .or_else(|| env.portal_base_content());
    write_file(&conf_path, &update_portals_conf(current.as_deref()), 0o644)?;
    Ok(())
}

fn restore_portal_registration(env: &XdgEnv) -> Result<(), String> {
    restore_file(env, PORTAL_SERVICE, &env.portal_service_path())?;
    restore_file(env, PORTAL_FILE, &env.portal_file_path())?;
    restore_file(env, PORTALS_CONF, &env.portals_conf_path())?;
    Ok(())
}

fn write_desktop_entry(env: &XdgEnv, exe: &Path) -> Result<(), String> {
    let path = env.desktop_entry_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("no se pudo crear {}: {error}", parent.display()))?;
    }
    std::fs::write(&path, desktop_entry(exe))
        .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).map_err(|error| {
        format!(
            "no se pudieron ajustar los permisos de {}: {error}",
            path.display()
        )
    })?;
    Ok(())
}

fn remove_from_mimeapps(env: &XdgEnv) -> Result<(), String> {
    let path = env.mimeapps_path();
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("no se pudo leer {}: {error}", path.display())),
    };
    let updated = remove_association(&content);
    if updated != content {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("no se pudo crear {}: {error}", parent.display()))?;
        }
        std::fs::write(&path, updated)
            .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct FakeRunner {
        calls: RefCell<Vec<Vec<String>>>,
        responses: RefCell<VecDeque<Result<String, String>>>,
    }

    impl FakeRunner {
        fn new(responses: &[Result<&str, &str>]) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                responses: RefCell::new(
                    responses
                        .iter()
                        .map(|response| match response {
                            Ok(value) => Ok(value.to_string()),
                            Err(error) => Err(error.to_string()),
                        })
                        .collect(),
                ),
            }
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.borrow().clone()
        }
    }

    impl Runner for FakeRunner {
        fn run(&self, program: &str, args: &[&str]) -> Result<String, String> {
            let mut call = vec![program.to_string()];
            call.extend(args.iter().map(|arg| arg.to_string()));
            self.calls.borrow_mut().push(call);
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err("llamada inesperada".to_string()))
        }
    }

    fn temp_env(name: &str) -> XdgEnv {
        let base = std::env::temp_dir().join(format!(
            "file-manager-defaults-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        XdgEnv {
            config_home: base.join("config"),
            data_home: base.join("data"),
            config_dirs: Vec::new(),
            data_dirs: Vec::new(),
        }
    }

    fn cleanup(env: &XdgEnv) {
        if let Some(base) = env.config_home.parent() {
            let _ = std::fs::remove_dir_all(base);
        }
    }

    fn call(program: &str, args: &[&str]) -> Vec<String> {
        let mut result = vec![program.to_string()];
        result.extend(args.iter().map(|arg| arg.to_string()));
        result
    }

    #[test]
    fn desktop_entry_content_and_exec_quoting() {
        let entry = desktop_entry(Path::new("/usr/bin/file-manager"));
        let expected = "[Desktop Entry]\n\
Type=Application\n\
Name=Explorador de archivos\n\
Comment=Explorador de archivos al estilo de Windows 11\n\
Exec=/usr/bin/file-manager %U\n\
Icon=system-file-manager\n\
Terminal=false\n\
Categories=System;Core;GTK;FileTools;FileManager;\n\
MimeType=inode/directory;\n\
StartupNotify=true\n";
        assert_eq!(entry, expected);

        let spaced = desktop_entry(Path::new("/opt/My Apps/file manager"));
        assert!(spaced.contains("Exec=\"/opt/My Apps/file manager\" %U\n"));

        let special = desktop_entry(Path::new("/tmp/a\"b\\c$d`e%f"));
        assert!(special.contains(r#"Exec="/tmp/a\\"b\\\\c\\$d\\`e%%f" %U"#));
    }

    #[test]
    fn remove_association_preserves_unrelated_entries() {
        let content = "[Default Applications]\n\
text/plain=foo.desktop\n\
inode/directory=file-manager.desktop\n\
image/png=bar.desktop\n\
\n\
[Added Associations]\n\
text/plain=foo.desktop;\n\
inode/directory=other.desktop;file-manager.desktop;\n\
inode/directory=file-manager.desktop;\n\
\n\
[Removed Associations]\n\
inode/directory=file-manager.desktop\n";
        let updated = remove_association(content);
        let expected = "[Default Applications]\n\
text/plain=foo.desktop\n\
image/png=bar.desktop\n\
\n\
[Added Associations]\n\
text/plain=foo.desktop;\n\
inode/directory=other.desktop;\n\
\n\
[Removed Associations]\n\
inode/directory=file-manager.desktop\n";
        assert_eq!(updated, expected);
    }

    #[test]
    fn remove_association_handles_no_match_and_no_trailing_newline() {
        let content = "[Default Applications]\ninode/directory=dummy.desktop";
        assert_eq!(remove_association(content), content);

        let content = "[Default Applications]\ninode/directory=file-manager.desktop";
        assert_eq!(remove_association(content), "[Default Applications]");
        assert_eq!(remove_association(""), "");
        assert_eq!(
            remove_association("[Default Applications]\ninode/directory=file-manager.desktop;\n"),
            "[Default Applications]\n"
        );
    }

    #[test]
    fn enable_and_disable_restore_previous_explorer() {
        let env = temp_env("restore");
        let exe = Path::new("/opt/My Apps/file-manager");
        let runner = FakeRunner::new(&[
            Ok("dummy.desktop"),
            Ok(""),
            Ok("file-manager.desktop"),
            Ok(""),
            Ok("dummy.desktop"),
        ]);
        let previous = enable(&runner, &env, exe, "").unwrap();
        assert_eq!(previous, "dummy.desktop");
        assert_eq!(
            runner.calls(),
            vec![
                call("xdg-mime", &["query", "default", "inode/directory"]),
                call(
                    "xdg-mime",
                    &["default", "file-manager.desktop", "inode/directory"]
                ),
                call("xdg-mime", &["query", "default", "inode/directory"]),
            ]
        );
        let desktop_path = env.desktop_entry_path();
        assert_eq!(
            std::fs::read_to_string(&desktop_path).unwrap(),
            desktop_entry(exe)
        );
        let mode = std::fs::metadata(&desktop_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o644);

        disable(&runner, &env, &previous).unwrap();
        assert_eq!(
            runner.calls()[3..],
            [
                call("xdg-mime", &["default", "dummy.desktop", "inode/directory"]),
                call("xdg-mime", &["query", "default", "inode/directory"]),
            ]
        );
        cleanup(&env);
    }

    #[test]
    fn enable_keeps_saved_previous_when_already_default() {
        let env = temp_env("already");
        let runner = FakeRunner::new(&[
            Ok("file-manager.desktop"),
            Ok(""),
            Ok("file-manager.desktop"),
        ]);
        let previous = enable(
            &runner,
            &env,
            Path::new("/usr/bin/file-manager"),
            "dummy.desktop",
        )
        .unwrap();
        assert_eq!(previous, "dummy.desktop");
        cleanup(&env);
    }

    #[test]
    fn enable_query_failure_changes_nothing() {
        let env = temp_env("query-fail");
        let runner = FakeRunner::new(&[Err("xdg-mime: fallo de consulta")]);
        let error = enable(
            &runner,
            &env,
            Path::new("/usr/bin/file-manager"),
            "dummy.desktop",
        )
        .unwrap_err();
        assert!(error.contains("fallo de consulta"));
        assert_eq!(
            runner.calls(),
            vec![call("xdg-mime", &["query", "default", "inode/directory"])]
        );
        assert!(!env.desktop_entry_path().exists());
        cleanup(&env);
    }

    #[test]
    fn enable_verify_failure_rolls_back_previous() {
        let env = temp_env("verify-fail");
        let runner = FakeRunner::new(&[Ok("dummy.desktop"), Ok(""), Ok("other.desktop"), Ok("")]);
        let error = enable(&runner, &env, Path::new("/usr/bin/file-manager"), "").unwrap_err();
        assert!(error.contains("other.desktop"));
        assert_eq!(
            runner.calls(),
            vec![
                call("xdg-mime", &["query", "default", "inode/directory"]),
                call(
                    "xdg-mime",
                    &["default", "file-manager.desktop", "inode/directory"]
                ),
                call("xdg-mime", &["query", "default", "inode/directory"]),
                call("xdg-mime", &["default", "dummy.desktop", "inode/directory"]),
            ]
        );
        cleanup(&env);
    }

    #[test]
    fn enable_verify_query_failure_removes_association_when_no_previous() {
        let env = temp_env("verify-query-fail");
        std::fs::create_dir_all(&env.config_home).unwrap();
        std::fs::write(
            env.mimeapps_path(),
            "[Default Applications]\ntext/plain=foo.desktop\ninode/directory=file-manager.desktop\n",
        )
        .unwrap();
        let runner = FakeRunner::new(&[Ok(""), Ok(""), Err("sin consulta")]);
        let error = enable(&runner, &env, Path::new("/usr/bin/file-manager"), "").unwrap_err();
        assert!(error.contains("sin consulta"));
        assert_eq!(
            std::fs::read_to_string(env.mimeapps_path()).unwrap(),
            "[Default Applications]\ntext/plain=foo.desktop\n"
        );
        cleanup(&env);
    }

    #[test]
    fn disable_without_previous_removes_only_our_association() {
        let env = temp_env("no-previous");
        std::fs::create_dir_all(&env.config_home).unwrap();
        std::fs::write(
            env.mimeapps_path(),
            "[Default Applications]\ntext/plain=foo.desktop\ninode/directory=file-manager.desktop\n\n[Added Associations]\ninode/directory=file-manager.desktop;bar.desktop;\nimage/png=bar.desktop;\n",
        )
        .unwrap();
        let runner = FakeRunner::new(&[Ok("")]);
        disable(&runner, &env, "").unwrap();
        assert_eq!(
            runner.calls(),
            vec![call("xdg-mime", &["query", "default", "inode/directory"])]
        );
        assert_eq!(
            std::fs::read_to_string(env.mimeapps_path()).unwrap(),
            "[Default Applications]\ntext/plain=foo.desktop\n\n[Added Associations]\ninode/directory=bar.desktop;\nimage/png=bar.desktop;\n"
        );
        cleanup(&env);
    }

    #[test]
    fn disable_failures_are_reported() {
        let env = temp_env("disable-fail");
        let runner = FakeRunner::new(&[Err("xdg-mime: no se pudo restaurar")]);
        let error = disable(&runner, &env, "dummy.desktop").unwrap_err();
        assert!(error.contains("no se pudo restaurar"));
        assert_eq!(
            runner.calls(),
            vec![call(
                "xdg-mime",
                &["default", "dummy.desktop", "inode/directory"]
            )]
        );

        let runner = FakeRunner::new(&[Ok(""), Ok("file-manager.desktop")]);
        let error = disable(&runner, &env, "dummy.desktop").unwrap_err();
        assert!(error.contains("file-manager.desktop"));

        std::fs::create_dir_all(&env.config_home).unwrap();
        std::fs::write(
            env.mimeapps_path(),
            "[Default Applications]\ninode/directory=file-manager.desktop\n",
        )
        .unwrap();
        let runner = FakeRunner::new(&[Ok("file-manager.desktop")]);
        let error = disable(&runner, &env, "").unwrap_err();
        assert!(error.contains("file-manager.desktop"));
        cleanup(&env);
    }

    #[test]
    fn is_default_reflects_query_result() {
        let runner = FakeRunner::new(&[Ok("file-manager.desktop"), Ok("dummy.desktop"), Err("x")]);
        assert_eq!(is_default(&runner), Some(true));
        assert_eq!(is_default(&runner), Some(false));
        assert_eq!(is_default(&runner), None);
    }

    #[test]
    fn xfce_helper_entry_and_helpers_rc_roundtrip() {
        let entry = xfce_helper_entry(Path::new("/opt/My Apps/file-manager"));
        assert!(entry.contains("Type=X-XFCE-Helper\n"));
        assert!(entry.contains("X-XFCE-Category=FileManager\n"));
        assert!(entry.contains("X-XFCE-Commands=\"/opt/My Apps/file-manager\";\n"));
        assert!(
            entry.contains("X-XFCE-CommandsWithParameter=\"/opt/My Apps/file-manager\" \"%s\";\n")
        );

        let original = "WebBrowser=thorium-browser\nFileManager=thunar\n";
        assert_eq!(
            update_helpers_rc(original, Some("file-manager")),
            "WebBrowser=thorium-browser\nFileManager=file-manager\n"
        );
        assert_eq!(
            update_helpers_rc("WebBrowser=thorium-browser\n", Some("file-manager")),
            "WebBrowser=thorium-browser\nFileManager=file-manager\n"
        );
        assert_eq!(
            update_helpers_rc(
                "WebBrowser=thorium-browser\nFileManager=file-manager\n",
                None
            ),
            "WebBrowser=thorium-browser\n"
        );
        assert_eq!(
            helpers_file_manager("WebBrowser=thorium-browser\nFileManager=thunar\n"),
            Some("thunar".to_string())
        );
        assert_eq!(helpers_file_manager("WebBrowser=thorium-browser\n"), None);
    }

    #[test]
    fn enable_registers_xfce_helper_and_dbus_services_and_disable_restores_them() {
        let env = temp_env("xfce-dbus");
        let exe = Path::new("/home/spin/.local/bin/file-manager");
        std::fs::create_dir_all(env.config_home.join("xfce4")).unwrap();
        std::fs::write(
            env.xfce_helpers_rc_path(),
            "WebBrowser=thorium-browser\nFileManager=thunar\n",
        )
        .unwrap();
        std::fs::create_dir_all(env.dbus_services_dir()).unwrap();
        std::fs::write(
            env.dbus_services_dir().join(FDO_SERVICE),
            "[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=maia --fm1\n",
        )
        .unwrap();
        let runner = FakeRunner::new(&[
            Ok("thunar.desktop"),
            Ok(""),
            Ok("file-manager.desktop"),
            Ok(""),
            Ok("thunar.desktop"),
        ]);
        let previous = enable(&runner, &env, exe, "").unwrap();
        assert_eq!(previous, "thunar.desktop");
        assert_eq!(
            std::fs::read_to_string(env.xfce_helper_path()).unwrap(),
            xfce_helper_entry(exe)
        );
        assert_eq!(
            std::fs::read_to_string(env.xfce_helpers_rc_path()).unwrap(),
            "WebBrowser=thorium-browser\nFileManager=file-manager\n"
        );
        assert_eq!(
            std::fs::read_to_string(env.dbus_services_dir().join(FDO_SERVICE)).unwrap(),
            dbus_service_entry("org.freedesktop.FileManager1", exe)
        );
        assert_eq!(
            std::fs::read_to_string(env.dbus_services_dir().join(XFCE_SERVICE)).unwrap(),
            dbus_service_entry("org.xfce.FileManager", exe)
        );

        disable(&runner, &env, &previous).unwrap();
        assert!(!env.xfce_helper_path().exists());
        assert_eq!(
            std::fs::read_to_string(env.xfce_helpers_rc_path()).unwrap(),
            "WebBrowser=thorium-browser\nFileManager=thunar\n"
        );
        assert_eq!(
            std::fs::read_to_string(env.dbus_services_dir().join(FDO_SERVICE)).unwrap(),
            "[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=maia --fm1\n"
        );
        assert!(!env.dbus_services_dir().join(XFCE_SERVICE).exists());
        cleanup(&env);
    }

    #[test]
    fn update_portals_conf_adds_filemanager_and_keeps_other_preferences() {
        assert_eq!(
            update_portals_conf(None),
            "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n"
        );
        assert_eq!(
            update_portals_conf(Some(
                "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=gtk;\n"
            )),
            "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n"
        );
        assert_eq!(
            update_portals_conf(Some(
                "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=gtk;filemanager;\n"
            )),
            "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n"
        );
        let already =
            "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n";
        assert_eq!(update_portals_conf(Some(already)), already);
        assert_eq!(
            update_portals_conf(Some("[preferred]\ndefault=gtk;\n[other]\nfoo=bar\n")),
            "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n[other]\nfoo=bar\n"
        );
        assert_eq!(
            update_portals_conf(Some("default=gtk;\nSettings=xapp;gtk;\n")),
            "default=gtk;\nSettings=xapp;gtk;\n\n[preferred]\norg.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n"
        );
    }

    #[test]
    fn enable_registers_portal_and_restores_existing_files() {
        let env = temp_env("portal-restore");
        let exe = Path::new("/opt/My Apps/file-manager");
        let original_conf = "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.Settings=xapp;gtk;\norg.freedesktop.impl.portal.FileChooser=gtk;\n";
        std::fs::create_dir_all(env.portals_conf_path().parent().unwrap()).unwrap();
        std::fs::write(env.portals_conf_path(), original_conf).unwrap();
        std::fs::create_dir_all(env.portal_file_path().parent().unwrap()).unwrap();
        std::fs::write(env.portal_file_path(), "[portal]\nDBusName=old\n").unwrap();
        let runner = FakeRunner::new(&[
            Ok("dummy.desktop"),
            Ok(""),
            Ok("file-manager.desktop"),
            Ok(""),
            Ok("dummy.desktop"),
        ]);
        let previous = enable(&runner, &env, exe, "").unwrap();
        assert_eq!(previous, "dummy.desktop");
        let service_entry = std::fs::read_to_string(env.portal_service_path()).unwrap();
        assert_eq!(service_entry, dbus_service_entry(PORTAL_BACKEND_NAME, exe));
        assert!(service_entry.ends_with(" --portal-backend\n"));
        assert_eq!(
            std::fs::read_to_string(env.portal_file_path()).unwrap(),
            portal_file_entry()
        );
        let conf = std::fs::read_to_string(env.portals_conf_path()).unwrap();
        assert!(conf.contains("default=gtk;\n"));
        assert!(conf.contains("org.freedesktop.impl.portal.Settings=xapp;gtk;\n"));
        assert!(conf.contains("org.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n"));
        let mode = std::fs::metadata(env.portals_conf_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o644);

        disable(&runner, &env, &previous).unwrap();
        assert!(!env.portal_service_path().exists());
        assert_eq!(
            std::fs::read_to_string(env.portal_file_path()).unwrap(),
            "[portal]\nDBusName=old\n"
        );
        assert_eq!(
            std::fs::read_to_string(env.portals_conf_path()).unwrap(),
            original_conf
        );
        cleanup(&env);
    }

    #[test]
    fn enable_builds_portals_conf_from_system_xfce_portals_conf() {
        let mut env = temp_env("portal-system");
        let base = env.config_home.parent().unwrap().to_path_buf();
        let sys = base.join("sysdata");
        std::fs::create_dir_all(sys.join("xdg-desktop-portal")).unwrap();
        std::fs::write(
            sys.join("xdg-desktop-portal").join("xfce-portals.conf"),
            "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.Settings=xapp;gtk;\n",
        )
        .unwrap();
        env.data_dirs = vec![sys];
        let exe = Path::new("/home/spin/.local/bin/file-manager");
        let runner = FakeRunner::new(&[
            Ok("thunar.desktop"),
            Ok(""),
            Ok("file-manager.desktop"),
            Ok(""),
            Ok("thunar.desktop"),
        ]);
        let previous = enable(&runner, &env, exe, "").unwrap();
        let conf = std::fs::read_to_string(env.portals_conf_path()).unwrap();
        assert!(conf.contains("default=gtk;\n"));
        assert!(conf.contains("org.freedesktop.impl.portal.Settings=xapp;gtk;\n"));
        assert!(conf.contains("org.freedesktop.impl.portal.FileChooser=filemanager;gtk;\n"));
        disable(&runner, &env, &previous).unwrap();
        assert!(!env.portals_conf_path().exists());
        cleanup(&env);
    }
}
