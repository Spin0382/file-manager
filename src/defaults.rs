use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const APP_DESKTOP: &str = "file-manager.desktop";
pub const DIRECTORY_MIME: &str = "inode/directory";
const DEFAULT_SECTION: &str = "[Default Applications]";
const ADDED_SECTION: &str = "[Added Associations]";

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
}

impl XdgEnv {
    pub fn from_env() -> Self {
        Self {
            config_home: xdg_home("XDG_CONFIG_HOME", ".config"),
            data_home: xdg_home("XDG_DATA_HOME", ".local/share"),
        }
    }

    pub fn desktop_entry_path(&self) -> PathBuf {
        self.data_home.join("applications").join(APP_DESKTOP)
    }

    pub fn mimeapps_path(&self) -> PathBuf {
        self.config_home.join("mimeapps.list")
    }
}

fn xdg_home(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| crate::places::home_dir().join(fallback))
}

pub fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Explorador de archivos\nComment=Explorador de archivos al estilo de Windows 11\nExec={} %F\nIcon=system-file-manager\nTerminal=false\nCategories=Utility;FileManager;\nMimeType=inode/directory;\nStartupNotify=true\n",
        quote_exec_arg(&exe.to_string_lossy())
    )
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
    register(runner, APP_DESKTOP)?;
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
Exec=/usr/bin/file-manager %F\n\
Icon=system-file-manager\n\
Terminal=false\n\
Categories=Utility;FileManager;\n\
MimeType=inode/directory;\n\
StartupNotify=true\n";
        assert_eq!(entry, expected);

        let spaced = desktop_entry(Path::new("/opt/My Apps/file manager"));
        assert!(spaced.contains("Exec=\"/opt/My Apps/file manager\" %F\n"));

        let special = desktop_entry(Path::new("/tmp/a\"b\\c$d`e%f"));
        assert!(special.contains(r#"Exec="/tmp/a\\"b\\\\c\\$d\\`e%%f" %F"#));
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
}
