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

fn assert_prompt_line(app: &Application, expected: &str) {
    assert_eq!(
        app.current_prompt_line().as_deref(),
        Some(expected),
        "prompt line"
    );
}

fn selected_text(app: &Application) -> String {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let range = doc.selection(view.id).primary();
    text.slice(range.from()..range.to()).to_string()
}

/// Yank `regval` into register `a`. With only one user register, it is the
/// first `<C-r>` menu entry; the next entry is the black-hole register.
#[tokio::test(flavor = "multi_thread")]
async fn prompt_tab_inserts_register_contents() -> anyhow::Result<()> {
    // <https://github.com/helix-editor/helix/issues/10892>
    test_key_sequence_with_input_text(
        None,
        ("#[|regval]#", "\"ay/<C-r><tab>", "#[|regval]#"),
        &|app| assert_prompt_line(app, "regval"),
        false,
    )
    .await?;

    // Typing the name inserts the same text and leaves the prompt open.
    test_key_sequence_with_input_text(
        None,
        ("#[|regval]#", "\"ay/<C-r>a", "#[|regval]#"),
        &|app| assert_prompt_line(app, "regval"),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_register_search_selects_match() -> anyhow::Result<()> {
    test_key_sequence_with_input_text(
        None,
        (
            "#[|regval]#\nother",
            "\"ayj/<C-r><tab><ret>",
            "#[|regval]#\nother",
        ),
        &|app| {
            assert!(
                app.current_prompt_line().is_none(),
                "search prompt still open"
            );
            assert_eq!(selected_text(app), "regval");
        },
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_register_tab_cycles() -> anyhow::Result<()> {
    // Second Tab is the black-hole register (empty). Shift-Tab restores `a`.
    test_key_sequence_with_input_text(
        None,
        ("#[|regval]#", "\"ay/<C-r><tab><tab>", "#[|regval]#"),
        &|app| assert_prompt_line(app, ""),
        false,
    )
    .await?;

    test_key_sequence_with_input_text(
        None,
        ("#[|regval]#", "\"ay/<C-r><tab><tab><S-tab>", "#[|regval]#"),
        &|app| assert_prompt_line(app, "regval"),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_register_tab_then_char_is_literal() -> anyhow::Result<()> {
    test_key_sequence_with_input_text(
        None,
        ("#[|regval]#", "\"ay/<C-r><tab>x", "#[|regval]#"),
        &|app| assert_prompt_line(app, "regvalx"),
        false,
    )
    .await?;

    test_key_sequence_with_input_text(
        None,
        ("#[|regval]#", "\"ay/<C-r>ax", "#[|regval]#"),
        &|app| assert_prompt_line(app, "regvalx"),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_register_tab_inserts_at_cursor() -> anyhow::Result<()> {
    test_key_sequence_with_input_text(
        None,
        ("#[|regval]#", "\"ay/ab<left><C-r><tab>", "#[|regval]#"),
        &|app| assert_prompt_line(app, "aregvalb"),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_backspace_leaves_register_completion() -> anyhow::Result<()> {
    // Cursor sits between `a` and `é`. Backspace leaves that byte index in the
    // middle of `é`. Search history still completes `é`, so Tab must use that
    // completion. Keeping the `<C-r>` anchor and treating the completion's
    // first character as a register name panics in `replace_range`.
    test_key_sequence_with_input_text(
        None,
        (
            "#[|x]#",
            "/ésaved<ret>/aé<left><C-r><backspace><tab>",
            "#[|x]#",
        ),
        &|app| assert_prompt_line(app, "ésaved"),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_register_tab_slash_submits_search() -> anyhow::Result<()> {
    // Enter after a tab-inserted `dir/` must run the search. A directory
    // completion would stay open because the line ends in '/'.
    test_key_sequence_with_input_text(
        None,
        (
            "#[|dir/]#\nkeep",
            "\"ayj/<C-r><tab><ret>",
            "#[|dir/]#\nkeep",
        ),
        &|app| {
            assert!(
                app.current_prompt_line().is_none(),
                "prompt still open with {:?}",
                app.current_prompt_line()
            );
            assert_eq!(selected_text(app), "dir/");
        },
        false,
    )
    .await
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
