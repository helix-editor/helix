use super::*;

use helix_core::diagnostic::Severity;
use helix_term::application::Application;

#[tokio::test(flavor = "multi_thread")]
async fn history_completion() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(":asdf<ret>:theme d<C-n><tab>"),
        Some(&|app| {
            assert!(!app.editor.is_err());
        }),
        false,
    )
    .await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_reset_anchor() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(":string wider than the terminal window causing the anchor location to be non zero which would panic when the line is deleted<C-u>"),
        Some(&|app| {
            assert!(!app.editor.is_err());
        }),
        false,
    )
    .await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn keymap_typable_uses_register() -> anyhow::Result<()> {
    let mut config = Config::default();
    config.keys.insert(
        helix_view::document::Mode::Normal,
        toml::from_str(r#"X = ":yank-join ,""#)?,
    );
    test_key_sequence(
        &mut AppBuilder::new()
            .with_config(config)
            .with_input_text("#[one|]#\n#(two|)#\n")
            .build()?,
        Some("\"aX"),
        Some(&|app| {
            assert!(!app.editor.is_err());
            assert_eq!(
                Some("one,two".into()),
                app.editor.registers.first('a', &app.editor)
            );
        }),
        false,
    )
    .await?;

    Ok(())
}

async fn test_statusline(
    line: &str,
    expected_status: &str,
    expected_severity: Severity,
) -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(&format!("{line}<ret>")),
        Some(&|app| {
            let (status, &severity) = app.editor.get_status().unwrap();
            assert_eq!(
                severity, expected_severity,
                "'{line}' printed {severity:?}: {status}"
            );
            assert_eq!(status.as_ref(), expected_status);
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn variable_expansion() -> anyhow::Result<()> {
    test_statusline(r#":echo %{cursor_line}"#, "1", Severity::Info).await?;
    // Double quotes can be used with expansions:
    test_statusline(
        r#":echo "line%{cursor_line}line""#,
        "line1line",
        Severity::Info,
    )
    .await?;
    // Within double quotes you can escape the percent token for an expansion by doubling it.
    test_statusline(
        r#":echo "%%{cursor_line}""#,
        "%{cursor_line}",
        Severity::Info,
    )
    .await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn unicode_expansion() -> anyhow::Result<()> {
    test_statusline(r#":echo %u{20}"#, " ", Severity::Info).await?;
    test_statusline(r#":echo %u{0020}"#, " ", Severity::Info).await?;
    test_statusline(r#":echo %u{25CF}"#, "●", Severity::Info).await?;
    // Not a valid Unicode codepoint:
    test_statusline(
        r#":echo %u{deadbeef}"#,
        "'echo': could not interpret 'deadbeef' as a Unicode character code",
        Severity::Error,
    )
    .await?;

    Ok(())
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn shell_expansion() -> anyhow::Result<()> {
    test_statusline(
        r#":echo %sh{echo "hello world"}"#,
        "hello world",
        Severity::Info,
    )
    .await?;

    // Shell expansion is recursive.
    test_statusline(":echo %sh{echo '%{cursor_line}'}", "1", Severity::Info).await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn register_expansion() -> anyhow::Result<()> {
    test_statusline(
        r#":set-register a hello world<ret>:echo %reg{a}"#,
        "hello world",
        Severity::Info,
    )
    .await?;
    test_statusline(r#":echo %reg{a}"#, "", Severity::Info).await?;
    test_statusline(
        r#":echo %reg{abc}"#,
        "'echo': Invalid register `abc`: should only be a single character",
        Severity::Error,
    )
    .await?;

    // Register expansion evaluation is *not* recursive.
    test_statusline(
        r#":set-register a b<ret>:set-register b hello<ret>:echo %reg{%reg{a}}"#,
        "'echo': Invalid register `%reg{a}`: should only be a single character",
        Severity::Error,
    )
    .await?;
    test_statusline(
        r#":set-register a hello<ret>:set-register b %%reg{a}<ret>:echo %reg{b}"#,
        "%reg{a}",
        Severity::Info,
    )
    .await?;

    // However, you can copy the contents of one register into another with this expansion if you
    // want to.
    test_statusline(
        r#":set-register a hello<ret>:set-register b %reg{a}<ret>:echo %reg{b}"#,
        "hello",
        Severity::Info,
    )
    .await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn percent_escaping() -> anyhow::Result<()> {
    test_statusline(
        r#":sh echo hello 10%"#,
        "'run-shell-command': '%' was not properly escaped. Please use '%%'",
        Severity::Error,
    )
    .await?;
    Ok(())
}

// Regression test for #15701: completing a directory whose name contains a
// space must leave the quote open so completion can descend into it, while
// completing a file closes the quote.
#[tokio::test(flavor = "multi_thread")]
async fn complete_path_with_space_in_directory() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::create_dir(dir.path().join("Some Directory"))?;
    std::fs::write(dir.path().join("Some Directory/inner.txt"), "")?;

    let prefix = dir.path().to_string_lossy().into_owned();

    // Completing the directory name keeps the quote open (no closing quote
    // after the trailing separator), so a further <tab> can descend.
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(&format!(":open {prefix}/Some<tab>")),
        Some(&|app| {
            let line = prompt_line_text(app);
            assert_eq!(
                line,
                format!("open '{prefix}/Some Directory/"),
                "line: {line}"
            );
        }),
        false,
    )
    .await?;

    // Descending into the directory and completing the file inside closes
    // the quote.
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(&format!(":open {prefix}/Some<tab><tab>")),
        Some(&|app| {
            let line = prompt_line_text(app);
            assert_eq!(
                line,
                format!("open '{prefix}/Some Directory/inner.txt'"),
                "line: {line}"
            );
        }),
        false,
    )
    .await?;

    Ok(())
}

fn prompt_line_text(app: &Application) -> String {
    app.prompt_line().expect("command prompt should be open")
}
