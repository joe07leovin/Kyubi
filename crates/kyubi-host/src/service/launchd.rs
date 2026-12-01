//! launchd (macOS): `kyubi service install` writes the LaunchDaemon file and its log rotation
//! (newsyslog) from service.toml and loads it; `uninstall` unloads it and removes both files,
//! never the data, settings or logs. launchd starts Kyubi itself, so there is no `run` here.

use std::path::{Path, PathBuf};

use anyhow::Context as _;

use super::{ServiceManager, Settings};

/// The daemon file, with `{name}` placeholders filled from service.toml.
const TEMPLATE: &str = include_str!("../../launchd.plist");

/// Runs `launchctl` with these arguments; returns whether it succeeded and what it printed.
pub type Launchctl = dyn Fn(&[String]) -> anyhow::Result<(bool, String)>;

/// launchd, the macOS service manager.
pub struct Launchd {
    /// The folder everything is written under: `/` on a Mac, a test folder in tests.
    root: PathBuf,
    launchctl: Box<Launchctl>,
}

impl std::fmt::Debug for Launchd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Launchd").field("root", &self.root).finish()
    }
}

impl Default for Launchd {
    fn default() -> Self {
        Self::system()
    }
}

/// `folder/file` with `/`, whatever system renders it: these files are macOS text, and the
/// same settings give the same bytes on every host.
fn posix(folder: &Path, file: &str) -> anyhow::Result<String> {
    let folder = folder
        .to_str()
        .with_context(|| format!("not valid text: {}", folder.display()))?;
    anyhow::ensure!(
        !folder.contains('\\') && !file.contains(['/', '\\']),
        "a macOS path holds a backslash: {folder}"
    );
    Ok(format!("{}/{file}", folder.trim_end_matches('/')))
}

/// Text put inside the daemon file's XML: the five XML characters escaped.
fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

impl Launchd {
    /// The Mac's own launchd.
    pub fn system() -> Self {
        Self::under(
            PathBuf::from("/"),
            Box::new(|args: &[String]| {
                let out = std::process::Command::new("launchctl")
                    .args(args)
                    .output()
                    .context("cannot run launchctl")?;
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&out.stderr));
                Ok((out.status.success(), text))
            }),
        )
    }

    /// launchd with its files under `root` and `launchctl` replaced (for tests).
    pub fn under(root: PathBuf, launchctl: Box<Launchctl>) -> Self {
        Self { root, launchctl }
    }

    fn settings(settings: &Settings) -> anyhow::Result<&super::LaunchdSettings> {
        settings
            .launchd
            .as_ref()
            .context("service.toml has no [launchd] section")
    }

    fn placed(&self, folder: &str, file: &str) -> PathBuf {
        self.root.join(folder.trim_start_matches('/')).join(file)
    }

    fn daemon_file(&self, settings: &Settings) -> anyhow::Result<PathBuf> {
        let l = Self::settings(settings)?;
        Ok(self.placed(&l.daemons, &format!("{}.plist", l.label)))
    }

    fn rotation_file(&self, settings: &Settings) -> anyhow::Result<PathBuf> {
        let l = Self::settings(settings)?;
        Ok(self.placed(&l.newsyslog, &format!("{}.conf", l.label)))
    }

    /// The daemon file for `program` running `config`, its output in `logs`.
    pub fn daemon(
        settings: &Settings,
        program: &Path,
        config: &Path,
        logs: &Path,
    ) -> anyhow::Result<String> {
        let l = Self::settings(settings)?;
        let text = |p: &Path| {
            p.to_str()
                .map(xml)
                .with_context(|| format!("not valid text: {}", p.display()))
        };
        let throttle = settings
            .service
            .restart_after_seconds
            .first()
            .copied()
            .unwrap_or(10);
        Ok(TEMPLATE
            .replace("{label}", &xml(&l.label))
            .replace("{user}", &xml(&l.user))
            .replace("{local_socket}", &xml(&l.local_socket))
            .replace("{program}", &text(program)?)
            .replace("{config}", &text(config)?)
            .replace("{log}", &xml(&posix(logs, &settings.logs.file_name)?))
            .replace("{throttle}", &throttle.to_string())
            .replace("{stop}", &settings.service.stop_seconds.to_string()))
    }

    /// The newsyslog line keeping Kyubi's output within `files` files of `file_bytes`.
    pub fn rotation(settings: &Settings, logs: &Path) -> anyhow::Result<String> {
        let l = Self::settings(settings)?;
        let log = posix(logs, &settings.logs.file_name)?;
        anyhow::ensure!(
            !log.contains(char::is_whitespace),
            "newsyslog cannot name a log path with a space: {log}"
        );
        let log = log.as_str();
        Ok(format!(
            "# Kyubi's own output, written by `kyubi service install` from service.toml.\n\
             # logfilename [owner:group] mode count size(KB) when flags\n\
             {log} {}: 640 {} {} * N\n",
            l.user,
            settings.logs.files,
            settings.logs.file_bytes / 1024
        ))
    }

    fn target(settings: &Settings) -> anyhow::Result<String> {
        Ok(format!("system/{}", Self::settings(settings)?.label))
    }
}

fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    kyubi_fs::save(path, text.as_bytes())
        .with_context(|| format!("cannot write {}", path.display()))
}

impl ServiceManager for Launchd {
    fn install(&self, settings: &Settings, config: &Path, logs: &Path) -> anyhow::Result<()> {
        let program = crate::update::installed_program()?;
        let daemon = self.daemon_file(settings)?;
        write(&daemon, &Self::daemon(settings, &program, config, logs)?)?;
        write(
            &self.rotation_file(settings)?,
            &Self::rotation(settings, logs)?,
        )?;
        // Loaded again from the new file: an earlier registration is unloaded first.
        let target = Self::target(settings)?;
        let _ = (self.launchctl)(&["bootout".into(), target.clone()]);
        let path = daemon
            .to_str()
            .context("the daemon path is not valid text")?;
        let (ok, text) = (self.launchctl)(&["bootstrap".into(), "system".into(), path.into()])?;
        anyhow::ensure!(ok, "launchctl could not load {path}: {}", text.trim());
        println!("Kyubi is registered with launchd as {target} and starts with this Mac.");
        Ok(())
    }

    fn uninstall(&self, settings: &Settings) -> anyhow::Result<()> {
        let target = Self::target(settings)?;
        // Not loaded is fine: the files still go.
        let _ = (self.launchctl)(&["bootout".into(), target.clone()])?;
        for file in [self.daemon_file(settings)?, self.rotation_file(settings)?] {
            match std::fs::remove_file(&file) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(e).with_context(|| format!("cannot remove {}", file.display()));
                }
            }
        }
        println!("{target} is removed. The data, settings and log folders stay.");
        Ok(())
    }

    fn status(&self, settings: &Settings) -> anyhow::Result<()> {
        let target = Self::target(settings)?;
        let (ok, text) = (self.launchctl)(&["print".into(), target.clone()])?;
        let state = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("state = "))
            .unwrap_or("unknown");
        if ok {
            println!("{target}: registered, {state}");
        } else {
            println!("{target}: not registered");
        }
        Ok(())
    }

    fn serve(&self, settings: Settings, _: PathBuf, _: PathBuf) -> anyhow::Result<()> {
        anyhow::bail!(
            "launchd starts Kyubi itself ({}); use `kyubi service status`",
            Self::target(&settings)?
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// The launchctl calls a test saw.
    type Calls = Arc<Mutex<Vec<Vec<String>>>>;

    fn recorded(answer: bool) -> (Calls, Box<Launchctl>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&calls);
        let run = Box::new(move |args: &[String]| {
            seen.lock()
                .map_err(|_| anyhow::anyhow!("poisoned"))?
                .push(args.to_vec());
            Ok((answer, "\tstate = running\n".to_owned()))
        });
        (calls, run)
    }

    #[test]
    fn the_daemon_file_is_written_from_the_settings_and_parses() {
        let settings = Settings::shipped().unwrap();
        let text = Launchd::daemon(
            &settings,
            Path::new("/Library/Kyubi/kyubi"),
            Path::new("/Library/Application Support/Kyubi/config/kyubi.toml"),
            Path::new("/Library/Logs/Kyubi"),
        )
        .unwrap();
        assert!(!text.contains('{'), "a placeholder is left: {text}");
        assert!(text.contains("<string>io.kyubi.kyubi</string>"));
        assert!(text.contains("<string>/Library/Logs/Kyubi/kyubi.log</string>"));
        assert!(text.contains("<integer>60</integer>"));
        assert!(text.contains("<string>update</string>"));
    }

    #[test]
    fn both_files_are_posix_text_on_every_host() {
        let settings = Settings::shipped().unwrap();
        let daemon = Launchd::daemon(
            &settings,
            Path::new("/Library/Kyubi/kyubi"),
            Path::new("/Library/Application Support/Kyubi/config/kyubi.toml"),
            Path::new("/Library/Logs/Kyubi/"),
        )
        .unwrap();
        let rotation = Launchd::rotation(&settings, Path::new("/Library/Logs/Kyubi")).unwrap();
        for text in [&daemon, &rotation] {
            assert!(!text.contains('\\'), "{text}");
            assert!(text.contains("/Library/Logs/Kyubi/kyubi.log"), "{text}");
        }
        assert!(Launchd::rotation(&settings, Path::new("C:\\Logs")).is_err());
    }

    #[test]
    fn a_path_cannot_add_xml_to_the_daemon_file() {
        let settings = Settings::shipped().unwrap();
        let text = Launchd::daemon(
            &settings,
            Path::new("/Library/Kyubi/kyubi"),
            Path::new("/tmp/a</string><string>--evil&x"),
            Path::new("/Library/Logs/Kyubi"),
        )
        .unwrap();
        assert!(text.contains("/tmp/a&lt;/string&gt;&lt;string&gt;--evil&amp;x"));
        assert_eq!(
            text.matches("<string>").count(),
            text.matches("</string>").count()
        );
    }

    #[test]
    fn install_writes_both_files_loads_them_and_uninstall_keeps_the_data() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("Library/Application Support/Kyubi");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("keep"), "data").unwrap();
        let settings = Settings::shipped().unwrap();
        let (calls, run) = recorded(true);
        let launchd = Launchd::under(root.path().to_path_buf(), run);
        launchd
            .install(
                &settings,
                &data.join("kyubi.toml"),
                Path::new("/Library/Logs/Kyubi"),
            )
            .unwrap();
        let daemon = root
            .path()
            .join("Library/LaunchDaemons/io.kyubi.kyubi.plist");
        let rotation = root.path().join("etc/newsyslog.d/io.kyubi.kyubi.conf");
        assert!(daemon.is_file() && rotation.is_file());
        let rotation_text = std::fs::read_to_string(&rotation).unwrap();
        assert!(rotation_text.contains("/Library/Logs/Kyubi/kyubi.log _kyubi: 640 5 10240 * N"));
        let words: Vec<String> = calls.lock().unwrap().iter().map(|c| c.join(" ")).collect();
        assert_eq!(words[0], "bootout system/io.kyubi.kyubi");
        assert!(
            words[1].starts_with("bootstrap system ") && words[1].ends_with("io.kyubi.kyubi.plist")
        );
        launchd.status(&settings).unwrap();
        launchd.uninstall(&settings).unwrap();
        assert!(!daemon.exists() && !rotation.exists());
        assert_eq!(std::fs::read_to_string(data.join("keep")).unwrap(), "data");
        // Uninstalling twice is fine.
        launchd.uninstall(&settings).unwrap();
    }

    #[test]
    fn a_load_that_launchctl_refuses_is_an_error_with_its_words() {
        let root = tempfile::tempdir().unwrap();
        let settings = Settings::shipped().unwrap();
        let (_, run) = recorded(false);
        let launchd = Launchd::under(root.path().to_path_buf(), run);
        let error = launchd
            .install(
                &settings,
                Path::new("/x/kyubi.toml"),
                Path::new("/Library/Logs/Kyubi"),
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("launchctl could not load"), "{error}");
        assert!(
            launchd
                .serve(settings, PathBuf::new(), PathBuf::new())
                .is_err()
        );
    }
}
