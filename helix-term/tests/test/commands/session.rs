use super::*;
use helix_core::{coords_at_pos, Position};
use helix_view::{current_ref, editor::Action};
use std::fs;
use std::path::Path;

fn sample_session() -> anyhow::Result<(tempfile::TempPath, String)> {
    let folder = helix_loader::data_dir().join("sessions");
    fs::create_dir_all(&folder)?;
    let tmp = tempfile::Builder::new()
        .prefix("session-suite-")
        .suffix(".json")
        .tempfile_in(&folder)?
        .into_temp_path();
    let name = tmp
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("session-")
        .unwrap()
        .to_owned();
    Ok((tmp, name))
}

fn active_file(app: &Application, path: &Path, row: usize, col: usize) {
    let (view, doc) = current_ref!(app.editor);
    assert_eq!(doc.path().unwrap(), helix_stdx::path::canonicalize(path));
    let text = doc.text().slice(..);
    assert_eq!(
        coords_at_pos(text, doc.selection(view.id).primary().cursor(text)),
        Position { row, col }
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn roundtrip_unicode_and_spaces() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a name 'with' spaces.txt");
    let b = dir.path().join("Київ 🐞.txt");
    fs::write(&a, "one\ntwo\nthree\n")?;
    fs::write(&b, "first\nα🦋e\u{301}лвів\n")?;
    let (file, name) = sample_session()?;
    let mut app = helpers::AppBuilder::new().with_file(&a, None).build()?;
    let view = app.editor.tree.focus;
    let (_, doc) = helix_view::current!(app.editor);
    doc.set_selection(view, Selection::point(5));
    app.editor.open(&b, Action::Replace)?;
    let (_, doc) = helix_view::current!(app.editor);
    doc.set_selection(view, Selection::point(10));
    let commands = format!(":session-write {name}<ret>:bca<ret>:session-read {name}<ret>");
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(&commands),
                Some(&|app| {
                    helpers::assert_status_not_error(&app.editor);
                    assert_eq!(app.editor.documents().count(), 2);
                    active_file(app, &b, 1, 3);
                    let data: serde_json::Value =
                        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
                    assert_eq!(data["files"].as_array().unwrap().len(), 2);
                    assert_eq!(data["files"][0]["row"], 1);
                    assert_eq!(data["files"][0]["col"], 1);
                }),
            ),
            (Some("ga"), Some(&|app| active_file(app, &a, 1, 1))),
            (Some("ga"), Some(&|app| active_file(app, &b, 1, 3))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_one_file_shown_in_two_views() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a");
    fs::write(&a, "abcdef\n")?;
    let (file, name) = sample_session()?;
    let mut app = helpers::AppBuilder::new().with_file(&a, None).build()?;
    let first = app.editor.tree.focus;
    let cmd = format!("l:sp<ret>ll:session-write {name}<ret>hh:session-read {name}<ret>");
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(&cmd),
                Some(&|app| {
                    helpers::assert_status_not_error(&app.editor);
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_ne!(app.editor.tree.focus, first);
                    active_file(app, &a, 0, 3);
                    let (_, doc) = current_ref!(app.editor);
                    assert_eq!(
                        doc.selection(first).primary().cursor(doc.text().slice(..)),
                        1
                    );
                    let saved: serde_json::Value =
                        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
                    assert_eq!(saved["files"].as_array().unwrap().len(), 1);
                }),
            ),
            (Some(":qa!<ret>"), None),
        ],
        true,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_file_and_shorter_line() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a");
    let b = dir.path().join("missing");
    fs::write(&a, "abc\n")?;
    let (file, name) = sample_session()?;
    fs::write(
        &file,
        serde_json::to_vec(&serde_json::json!({"version":1,"files":[
            {"path":a,"row":900,"col":800},{"path":b,"row":0,"col":0}
        ]}))?,
    )?;
    let mut app = helpers::AppBuilder::new().build()?;
    test_key_sequence(
        &mut app,
        Some(&format!(":session-read {name}<ret>")),
        Some(&|app| {
            assert_eq!(app.editor.documents().count(), 1);
            active_file(app, &a, 0, 3);
            assert!(app.editor.document_by_path(&b).is_none());
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn keep_dirty_and_unrelated() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    fs::write(&a, "clean\n")?;
    fs::write(&b, "unrelated\n")?;
    let (file, name) = sample_session()?;
    fs::write(
        &file,
        serde_json::to_vec(&serde_json::json!({"version":1,"files":[{"path":a,"row":0,"col":0}]}))?,
    )?;
    let mut app = helpers::AppBuilder::new().with_file(&b, None).build()?;
    app.editor.open(&a, Action::Replace)?;
    let cmd = format!("isecret<esc>:session-read {name}<ret>");
    test_key_sequence(
        &mut app,
        Some(&cmd),
        Some(&|app| {
            assert_eq!(app.editor.documents().count(), 2);
            let (v, d) = current_ref!(app.editor);
            assert!(d.is_modified());
            assert_eq!(d.text().to_string(), "secretclean\n");
            assert_ne!(d.selection(v.id).primary().cursor(d.text().slice(..)), 0);
            assert_eq!(fs::read_to_string(&a).unwrap(), "clean\n");
            assert!(app.editor.document_by_path(&b).is_some());
        }),
        false,
    )
    .await
}
