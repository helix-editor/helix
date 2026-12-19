use helix_loader::{find_workspace, workspace_config_file, workspace_lang_config_file};
use helix_stdx::env::{current_working_dir, set_current_working_dir};
use helix_term::config::Config;
use std::{fs, process::Command};

// Keep process-wide loader initialization and cwd changes isolated in this test binary.
#[test]
fn project_config_dir() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let repo = tmp.path().join("repo");
    let nested = repo.join("src");
    let shared = tmp.path().join("shared");
    fs::create_dir_all(&nested)?;
    fs::create_dir(repo.join(".helix"))?;
    fs::create_dir_all(shared.join(".helix"))?;
    let user = tmp.path().join("user.toml");
    let trust = |dir: &str| {
        fs::write(
            &user,
            format!("[editor]\nmouse = true\n[editor.workspace-trust]\ntrusted = ['**/{dir}']\n"),
        )
    };
    trust("shared")?;
    let config = shared.join(".helix/config.toml");
    fs::write(&config, "[editor]\nmouse = false")?;
    fs::write(
        shared.join(".helix/languages.toml"),
        r#"
        [[language]]
        name = "testlang"
        scope = "source.testlang"
        file-types = ["testlang"]
    "#,
    )?;

    let hx = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hx"));
        cmd.current_dir(&nested)
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("XDG_DATA_HOME", tmp.path())
            .env("XDG_CACHE_HOME", tmp.path())
            .arg("--config")
            .arg(&user);
        cmd
    };
    for path in [None, Some(""), Some("missing"), Some("../../user.toml")] {
        let output = hx().arg("--project-config-dir").args(path).output()?;
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--project-config-dir"));
    }
    let has_language = || -> anyhow::Result<bool> {
        let output = hx()
            .args([
                "--project-config-dir",
                "../../shared",
                "--health",
                "testlang",
            ])
            .output()?;
        assert!(output.status.success());
        Ok(String::from_utf8(output.stdout)?.contains("Configured language servers"))
    };
    assert!(has_language()?);

    let original = current_working_dir();
    set_current_working_dir(&nested)?;
    helix_loader::initialize_config_file(Some(user.clone()));
    assert_eq!(workspace_config_file(), repo.join(".helix/config.toml"));
    assert_eq!(
        workspace_lang_config_file(),
        repo.join(".helix/languages.toml")
    );
    helix_loader::initialize_project_config_dir(shared.clone());
    assert!(!Config::load_default().unwrap().editor.mouse);
    assert_eq!(current_working_dir(), nested);
    assert_eq!(
        helix_stdx::path::canonicalize("main.rs"),
        nested.join("main.rs")
    );
    let (workspace, is_cwd) = find_workspace();
    assert_eq!(
        helix_lsp::find_lsp_workspace("main.rs", &Default::default(), &[], &workspace, is_cwd),
        Some(repo.clone())
    );

    set_current_working_dir(&repo)?;
    assert!(!Config::load_default().unwrap().editor.mouse);
    trust("repo")?;
    assert!(Config::load_default().unwrap().editor.mouse);
    assert!(!has_language()?);
    set_current_working_dir(original)?;
    Ok(())
}

#[test]
fn project_config_without_user_config() -> anyhow::Result<()> {
    // Use a fresh loader and keep the persisted trust grant out of the user's data directory.
    let Some(root) = std::env::var_os("HELIX_TEST_CONFIG_ROOT") else {
        let tmp = tempfile::tempdir()?;
        let output = Command::new(std::env::current_exe()?)
            .args(["--exact", "project_config_without_user_config"])
            .current_dir(tmp.path())
            .env("HELIX_TEST_CONFIG_ROOT", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("XDG_DATA_HOME", tmp.path())
            .env("APPDATA", tmp.path())
            .output()?;
        assert!(output.status.success(), "{output:?}");
        return Ok(());
    };

    let root = std::path::PathBuf::from(root);
    assert!(helix_loader::data_dir().starts_with(&root));
    assert!(helix_loader::config_dir().starts_with(&root));
    helix_loader::initialize_config_file(None);
    assert!(!helix_loader::config_file().exists());

    let shared = root.join("shared");
    fs::create_dir_all(shared.join(".helix"))?;
    fs::write(shared.join(".helix/config.toml"), "[editor]\nmouse = false")?;
    helix_loader::initialize_project_config_dir(shared.clone());
    let trust = helix_loader::workspace_trust::WorkspaceTrust::new(Default::default());
    trust.trust(&shared);
    assert!(!Config::load_default().unwrap().editor.mouse);
    trust.untrust(&shared);
    assert!(Config::load_default().unwrap().editor.mouse);
    assert!(!helix_loader::config_file().exists());
    Ok(())
}
