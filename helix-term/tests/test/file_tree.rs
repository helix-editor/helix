use super::*;

use helix_term::application::Application;
use helix_view::{
    doc,
    editor::{FileTreeConfig, FileTreePosition},
    graphics::Rect,
    view,
};

// The tests run in this repository, so the tree shows its root. The terminal is 120 columns wide.

/// Opens the tree and the `docs` directory in it, which has four files.
const OPEN_DOCS: &str = "<space>E/^docs$<ret>l";

fn view_area(app: &Application) -> Rect {
    view!(app.editor).area
}

fn file_name(app: &Application) -> Option<String> {
    let name = doc!(app.editor).path()?.file_name()?;
    Some(name.to_string_lossy().into_owned())
}

fn app_with_tree(position: FileTreePosition, width: u16) -> anyhow::Result<Application> {
    let mut config = test_config();
    config.editor.file_tree = FileTreeConfig { position, width };
    AppBuilder::new().with_config(config).build()
}

#[tokio::test(flavor = "multi_thread")]
async fn toggle_makes_room() -> anyhow::Result<()> {
    test_key_sequences(
        &mut AppBuilder::new().build()?,
        vec![
            (
                Some("<space>E"),
                Some(&|app| {
                    assert_eq!((view_area(app).x, view_area(app).width), (30, 90));
                }),
            ),
            (
                // it stays open without the focus
                Some("<esc>ihello<esc>"),
                Some(&|app| {
                    assert!(doc!(app.editor).text().to_string().starts_with("hello"));
                    assert_eq!(view_area(app).x, 30);
                }),
            ),
            (
                Some("<space>E"),
                Some(&|app| {
                    assert_eq!((view_area(app).x, view_area(app).width), (0, 120));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn position_and_width() -> anyhow::Result<()> {
    test_key_sequence(
        &mut app_with_tree(FileTreePosition::Right, 40)?,
        Some("<space>E"),
        Some(&|app| assert_eq!((view_area(app).x, view_area(app).width), (0, 80))),
        false,
    )
    .await?;
    test_key_sequence(
        &mut app_with_tree(FileTreePosition::Left, 1000)?,
        Some("<space>E"),
        Some(&|app| assert_eq!((view_area(app).x, view_area(app).width), (100, 20))),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn navigate_and_open() -> anyhow::Result<()> {
    for (keys, expected) in [
        ("j<ret>", "CONTRIBUTING.md"),
        ("ll", "CONTRIBUTING.md"),
        ("4jk<ret>", "releases.md"),
        // back to the directory, which closes and opens again
        ("3jhhlj<ret>", "CONTRIBUTING.md"),
        // searches use smart case, wrap around and repeat
        ("/contributing<ret><ret>", "CONTRIBUTING.md"),
        ("jjj/CONTRIB<ret><ret>", "CONTRIBUTING.md"),
        ("/^(arch|rel).*md$<ret>n<ret>", "releases.md"),
        ("/^(arch|rel).*md$<ret>nN<ret>", "architecture.md"),
        // a cancelled search doesn't move
        ("j/vision<esc><ret>", "CONTRIBUTING.md"),
    ] {
        test_key_sequences(
            &mut AppBuilder::new().build()?,
            vec![
                (
                    Some(&format!("{OPEN_DOCS}{keys}")),
                    Some(&|app| {
                        assert_eq!(file_name(app).as_deref(), Some(expected), "{keys}");
                        assert_eq!(app.editor.tree.views().count(), 1);
                        assert_eq!(app.editor.count, None);
                    }),
                ),
                (
                    // the file has focus now
                    Some("iX<esc>"),
                    Some(&|app| assert!(doc!(app.editor).text().to_string().starts_with('X'))),
                ),
            ],
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn open_in_split() -> anyhow::Result<()> {
    for (keys, is_vertical) in [
        ("<C-v>", true),
        ("<C-w>v", true),
        ("<C-s>", false),
        ("<C-w>s", false),
    ] {
        test_key_sequences(
            &mut AppBuilder::new().build()?,
            vec![
                (
                    Some(&format!("{OPEN_DOCS}j{keys}")),
                    Some(&|app| {
                        assert_eq!(file_name(app).as_deref(), Some("CONTRIBUTING.md"));
                        let areas: Vec<_> = app.editor.tree.views().map(|(v, _)| v.area).collect();
                        assert_eq!(areas.len(), 2);
                        assert_eq!(areas[0].y == areas[1].y, is_vertical, "{keys}");
                        assert!(areas.iter().all(|area| area.x >= 30));
                    }),
                ),
                (Some(":qa!<ret>"), None),
            ],
            true,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_do_not_edit_the_document() -> anyhow::Result<()> {
    let text = "one two";
    test_key_sequences(
        &mut AppBuilder::new().with_input_text("#[one|]# two").build()?,
        vec![
            (
                Some("<space>E"),
                Some(&|app| helpers::assert_status_not_error(&app.editor)),
            ),
            (
                Some("dcx<space>pu"),
                Some(&|app| {
                    assert_eq!(doc!(app.editor).text().to_string(), text);
                    assert_eq!(app.editor.mode(), helix_view::document::Mode::Normal);
                }),
            ),
            (
                Some("<esc>d"),
                Some(&|app| assert_eq!(doc!(app.editor).text().to_string(), " two")),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn window_keys_move_between_tree_and_editor() -> anyhow::Result<()> {
    // `d` only deletes if the editor has focus
    for (position, keys, is_deleted) in [
        (FileTreePosition::Left, "<C-w>l", true),
        (FileTreePosition::Left, "<C-w>h", false),
        (FileTreePosition::Left, "<C-w>w", true),
        (FileTreePosition::Left, "<C-w>w<C-w>w", false),
        (FileTreePosition::Left, "<C-w>l<C-w>h", false),
        (FileTreePosition::Left, "<esc><C-w>l", true),
        (FileTreePosition::Left, "<esc><C-w>e", false),
        (FileTreePosition::Right, "<C-w>h", true),
        (FileTreePosition::Right, "<C-w>l", false),
        (FileTreePosition::Right, "<C-w>h<C-w>l", false),
        // closes the tree, not the view
        (FileTreePosition::Left, "<C-w>q", true),
    ] {
        let mut app = app_with_tree(position, 30)?;
        test_key_sequence(
            &mut app,
            Some(&format!("ione<esc>%<space>E{keys}d")),
            Some(&|app| {
                let text = doc!(app.editor).text().to_string();
                assert_eq!(!text.contains("one"), is_deleted, "{position:?} {keys}");
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_file_elsewhere_takes_the_focus() -> anyhow::Result<()> {
    let file = temp_file_with_contents("one")?;
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(&format!(
            "<space>E:o {}<ret>%d",
            file.path().to_string_lossy()
        )),
        Some(&|app| assert!(!doc!(app.editor).text().to_string().contains("one"))),
        false,
    )
    .await
}

#[cfg(not(windows))]
mod mouse {
    use super::*;
    use helix_view::current_ref;
    use termina::event::{Event, Modifiers, MouseButton, MouseEvent, MouseEventKind};

    async fn send(app: &mut Application, kind: MouseEventKind, column: u16, row: u16) {
        app.handle_terminal_events(Ok(Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: Modifiers::NONE,
        })))
        .await;
    }

    fn selection(app: &Application) -> (usize, usize) {
        let (view, doc) = current_ref!(app.editor);
        let range = doc.selection(view.id).primary();
        (range.from(), range.to())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn clicks() -> anyhow::Result<()> {
        const LEFT: MouseButton = MouseButton::Left;
        let mut app = AppBuilder::new()
            .with_input_text("#[h|]#ello world")
            .build()?;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut rx = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
        for key in helix_view::input::parse_macro("<space>E")? {
            tx.send(Ok(Event::Key(key.into())))?;
        }
        app.event_loop_until_idle(&mut rx).await;

        let (view, doc) = current_ref!(app.editor);
        let text_x = view.inner_area(doc).x;
        assert!(text_x > 30);

        // a click in the editor lands on the text under the mouse
        send(&mut app, MouseEventKind::Down(LEFT), text_x + 4, 0).await;
        send(&mut app, MouseEventKind::Up(LEFT), text_x + 4, 0).await;
        assert_eq!(selection(&app), (4, 5));

        // dragging from the tree, here from its title, doesn't select text
        let title_y = app.editor.tree.area().bottom() - 1;
        send(&mut app, MouseEventKind::Down(LEFT), 3, title_y).await;
        send(&mut app, MouseEventKind::Drag(LEFT), text_x + 8, 0).await;
        send(&mut app, MouseEventKind::Up(LEFT), text_x + 8, 0).await;
        assert_eq!(selection(&app), (4, 5));

        // but dragging in the editor does
        send(&mut app, MouseEventKind::Down(LEFT), text_x, 0).await;
        send(&mut app, MouseEventKind::Drag(LEFT), text_x + 4, 0).await;
        send(&mut app, MouseEventKind::Up(LEFT), text_x + 4, 0).await;
        assert_eq!(selection(&app), (0, 5));
        Ok(())
    }
}
