#[macro_use]
extern crate helix_view;

pub mod application;
pub mod args;
pub mod commands;
pub mod compositor;
pub mod config;
pub mod events;
pub mod health;
pub mod job;
pub mod keymap;
pub mod logging;
pub mod ui;

#[cfg(not(windows))]
use std::env::var_os;

use std::path::Path;
use std::process::Stdio;

use futures_util::Future;
mod handlers;

use helix_stdx::Url;
use ignore::DirEntry;

#[cfg(windows)]
fn true_color() -> bool {
    true
}

#[cfg(not(windows))]
fn true_color() -> bool {
    if var_os("COLORTERM").is_some_and(|v| v == "truecolor" || v == "24bit")
        || var_os("WSL_DISTRO_NAME").is_some()
    {
        return true;
    }

    match termini::TermInfo::from_env() {
        Ok(t) => {
            t.extended_cap("RGB").is_some()
                || t.extended_cap("Tc").is_some()
                || (t.extended_cap("setrgbf").is_some() && t.extended_cap("setrgbb").is_some())
        }
        Err(_) => false,
    }
}

/// Heuristic "is this a binary (non-text) file?" check over a leading chunk of a
/// file. Replaces the `content_inspector` crate — we only need the binary/text
/// verdict, not its encoding classification.
///
/// A leading byte-order mark marks the content as text (UTF-16/32 text
/// legitimately contains NUL bytes, so it must be excluded before the NUL scan);
/// otherwise a NUL byte in the first kilobyte — or a known binary magic number —
/// means binary.
pub(crate) fn is_binary(buffer: &[u8]) -> bool {
    // UTF-32 BOMs must be checked before UTF-16 (their BOMs overlap).
    const BYTE_ORDER_MARKS: &[&[u8]] = &[
        &[0xEF, 0xBB, 0xBF],       // UTF-8
        &[0x00, 0x00, 0xFE, 0xFF], // UTF-32BE
        &[0xFF, 0xFE, 0x00, 0x00], // UTF-32LE
        &[0xFE, 0xFF],             // UTF-16BE
        &[0xFF, 0xFE],             // UTF-16LE
    ];

    if BYTE_ORDER_MARKS.iter().any(|bom| buffer.starts_with(bom)) {
        return false;
    }

    let scan = &buffer[..buffer.len().min(1024)];
    scan.contains(&0) || buffer.starts_with(b"%PDF") || buffer.starts_with(b"\x89PNG")
}

/// Function used for filtering dir entries in the various file pickers.
fn filter_picker_entry(entry: &DirEntry, root: &Path, dedup_symlinks: bool) -> bool {
    // We always want to ignore popular VCS directories, otherwise if
    // `ignore` is turned off, we end up with a lot of noise
    // in our picker.
    if matches!(
        entry.file_name().to_str(),
        Some(".git" | ".pijul" | ".jj" | ".hg" | ".svn")
    ) {
        return false;
    }

    // We also ignore symlinks that point inside the current directory
    // if `dedup_links` is enabled.
    if dedup_symlinks && entry.path_is_symlink() {
        return entry
            .path()
            .canonicalize()
            .ok()
            .is_some_and(|path| !path.starts_with(root));
    }

    true
}

/// Returns the directory against which global gitignore (`core.excludesfile`)
/// patterns should be resolved when walking `root`.
///
/// Git interprets rooted patterns in `core.excludesfile` (e.g. `/foo/bar`)
/// relative to the repository worktree root. Falling back to `root` avoids
/// relying on the process's current working directory, which may differ from
/// `root` (e.g. when opening a subdirectory, another workspace, or a symlinked
/// working directory).
pub(crate) fn git_global_root(root: &Path) -> &Path {
    root.ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(root)
}

/// Constructs a `WalkBuilder` configured with `FilePickerConfig` for `root`.
pub(crate) fn file_picker_walk_builder(
    root: &Path,
    config: &helix_view::editor::FilePickerConfig,
) -> ignore::WalkBuilder {
    let dedup_symlinks = config.deduplicate_links;
    let absolute_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());

    let mut walk_builder = ignore::WalkBuilder::new(root);
    walk_builder
        .hidden(config.hidden)
        .parents(config.parents)
        .ignore(config.ignore)
        .follow_links(config.follow_symlinks)
        .git_ignore(config.git_ignore)
        .git_global(config.git_global)
        .git_exclude(config.git_exclude)
        .current_dir(git_global_root(root))
        .max_depth(config.max_depth)
        .filter_entry(move |entry| filter_picker_entry(entry, &absolute_root, dedup_symlinks))
        .add_custom_ignore_filename(helix_loader::config_dir().join("ignore"))
        .add_custom_ignore_filename(".helix/ignore");
    walk_builder
}

/// Opens URL in external program.
fn open_external_url_callback(
    url: Url,
) -> impl Future<Output = Result<job::Callback, anyhow::Error>> + Send + 'static {
    let commands = open::commands(url.as_str());
    async {
        for cmd in commands {
            let mut command: tokio::process::Command = cmd.into();
            command.stdin(Stdio::null());
            let output = match command.output().await {
                Ok(output) => output,
                Err(err) => {
                    log::debug!("Failed to launch external URL opener: {err}");
                    continue;
                }
            };
            if output.status.success() {
                return Ok(job::Callback::Editor(Box::new(|_| {})));
            }
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            log::warn!(
                "External URL opener exited with status {}. stdout: {:?}, stderr: {:?}",
                output.status,
                stdout.trim(),
                stderr.trim()
            );
        }
        Ok(job::Callback::Editor(Box::new(move |editor| {
            editor.set_error("Opening URL in external program failed")
        })))
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::path::PathBuf;

    use helix_view::editor::FilePickerConfig;

    use super::{file_picker_walk_builder, is_binary};

    struct EnvVarGuard {
        key: &'static str,
        prev: Option<OsString>,
    }

    impl EnvVarGuard {
        fn set(key: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
            let prev = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, prev }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[test]
    fn binary_detection() {
        assert!(!is_binary(b""));
        assert!(!is_binary(b"plain text\nsecond line"));
        // a NUL byte in the scanned range -> binary
        assert!(is_binary(b"text\0with nul"));
        // binary magic numbers with no NUL prefix
        assert!(is_binary(b"%PDF-1.7 ..."));
        assert!(is_binary(b"\x89PNG\r\n"));
        // a BOM marks the content as text even though it carries NUL bytes
        assert!(!is_binary(b"\xFF\xFEt\0e\0x\0t\0")); // UTF-16LE
        assert!(!is_binary(b"\x00\x00\xFE\xFFtext")); // UTF-32BE
        assert!(!is_binary(b"\xEF\xBB\xBFtext")); // UTF-8 BOM
    }

    #[test]
    fn file_picker_respects_core_excludesfile_rooted_patterns() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let repo = tmp.path().join("repo");
        let ignored_dir = repo.join("compiler").join("rustc_public").join("src");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(&ignored_dir).unwrap();

        let kept_file = repo.join("compiler").join("kept.rs");
        let ignored_file = ignored_dir.join("alloc.rs");
        fs::write(&kept_file, "fn kept() {}\n").unwrap();
        fs::write(&ignored_file, "fn vtable_allocation() {}\n").unwrap();

        let excludes_file = home.join(".gitexclude");
        fs::write(&excludes_file, "/compiler/rustc_public/**\n").unwrap();
        fs::write(
            home.join(".gitconfig"),
            "[core]\n\texcludesfile = ~/.gitexclude\n",
        )
        .unwrap();

        let _home_guard = EnvVarGuard::set("HOME", &home);
        let _userprofile_guard = EnvVarGuard::set("USERPROFILE", &home);
        let _xdg_guard = EnvVarGuard::set("XDG_CONFIG_HOME", home.join(".config"));

        let collect_files = |root: &std::path::Path, git_global: bool| -> Vec<PathBuf> {
            let config = FilePickerConfig {
                git_global,
                ..Default::default()
            };
            file_picker_walk_builder(root, &config)
                .build()
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .map(|e| e.into_path())
                .collect()
        };

        // Walking the repo root from a different process CWD must still apply
        // rooted patterns in core.excludesfile relative to the repo root.
        let files = collect_files(&repo, true);
        assert!(files.contains(&kept_file), "kept file should be included");
        assert!(
            !files.contains(&ignored_file),
            "file matched by core.excludesfile should be excluded when git_global is true"
        );

        // Walking a subdirectory of the repo must still resolve rooted
        // core.excludesfile patterns relative to the git repository root.
        let sub_files = collect_files(&repo.join("compiler"), true);
        assert!(
            sub_files.contains(&kept_file),
            "kept file in subdir should be included"
        );
        assert!(
            !sub_files.contains(&ignored_file),
            "file in subdir matched by core.excludesfile should be excluded when git_global is true"
        );

        // Disabling git_global must include the file again.
        let all_files = collect_files(&repo, false);
        assert!(all_files.contains(&kept_file));
        assert!(all_files.contains(&ignored_file));
    }
}
