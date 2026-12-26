use std::sync::{Arc, Mutex};

use helix_lsp::lsp::MessageActionItem;
use helix_term::{
    application::Application,
    ui::{PromptEvent, Select},
};

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn select_navigates_with_j_and_k() -> anyhow::Result<()> {
    let picked: Arc<Mutex<Option<String>>> = Arc::default();
    let picked_by_select = picked.clone();
    let push_select = move |_: &Application| {
        let picked = picked_by_select.clone();
        helix_term::job::dispatch_blocking(move |_, compositor| {
            let options = ["a", "b", "c"].map(|title| MessageActionItem {
                title: title.to_string(),
                properties: Default::default(),
            });
            let select = Select::new("pick", options, (), move |_, option, event| {
                if event == PromptEvent::Validate {
                    *picked.lock().unwrap() = Some(option.title.clone());
                }
            });
            compositor.push(Box::new(select));
        });
    };

    test_key_sequences(
        &mut AppBuilder::new().build()?,
        vec![
            (None, Some(&push_select)),
            (None, None),
            (
                Some("jjk<ret>"),
                Some(&|app| {
                    let text = helix_view::doc!(app.editor).text();
                    assert_eq!(text, helix_core::NATIVE_LINE_ENDING.as_str());
                }),
            ),
        ],
        false,
    )
    .await?;

    assert_eq!(picked.lock().unwrap().as_deref(), Some("b"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn completion_menu_inserts_j_and_k() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("juke.txt"), "")?;
    std::fs::write(dir.path().join("jukebox.txt"), "")?;
    let file = dir.path().join("doc.txt");
    std::fs::write(&file, "\n")?;
    test_key_sequences(
        &mut AppBuilder::new().with_file(&file, None).build()?,
        vec![
            (
                Some("i./<C-x>"),
                Some(&|app| assert!(app.editor.last_completion.is_some())),
            ),
            (
                Some("jukebox"),
                Some(&|app| {
                    assert!(app.editor.last_completion.is_some());
                    assert_eq!(helix_view::doc!(app.editor).text(), "./jukebox\n");
                }),
            ),
        ],
        false,
    )
    .await
}
