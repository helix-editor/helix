use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn forward_delete_closes_completion() -> anyhow::Result<()> {
    // Path completion offers `alpha.txt` for `./al`.
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("alpha.txt"), "")?;
    let file = dir.path().join("doc.txt");
    std::fs::write(&file, "./alXYZ\n")?;
    let mut app = AppBuilder::new().with_file(&file, None).build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("4li<C-x>"),
                Some(&|app| assert!(app.editor.last_completion.is_some())),
            ),
            (
                Some("<del>"),
                Some(&|app| {
                    assert!(app.editor.last_completion.is_none());
                    assert_eq!(helix_view::doc!(app.editor).text(), "./alYZ\n");
                }),
            ),
        ],
        false,
    )
    .await
}
