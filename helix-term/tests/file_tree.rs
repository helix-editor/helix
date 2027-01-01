//! Integration tests of the file tree. They have a binary of their own as the tree shows the
//! working directory, which all tests of a binary share.

#![cfg(feature = "integration")]

#[path = "test/helpers.rs"]
#[allow(dead_code)]
mod helpers;

use std::{
    fs,
    path::{Path, PathBuf},
};

use helix_term::application::Application;
use helix_view::{
    current_ref, doc,
    document::Mode,
    editor::{FileTreeConfig, FileTreePosition},
    graphics::Rect,
    view, Document,
};
use tokio::sync::{Mutex, MutexGuard};

use helpers::*;

/// Only one test at a time can use the working directory.
static WORKING_DIRECTORY: Mutex<()> = Mutex::const_new(());

/// A temporary directory that is the working directory until this is dropped.
struct Sandbox {
    root: PathBuf,
    config: helix_term::config::Config,
    _dir: tempfile::TempDir,
    _guard: MutexGuard<'static, ()>,
}

const FILES: &[&str] = &["a/one", "a/two", "b/three", "x", "y", "z"];

type Check<'a> = &'a dyn Fn(&Application);

impl Sandbox {
    /// The content of each file is its path.
    async fn new(files: &[&str]) -> anyhow::Result<Self> {
        let guard = WORKING_DIRECTORY.lock().await;
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for file in files {
            fs::create_dir_all(root.join(file).parent().unwrap())?;
            fs::write(root.join(file), file)?;
        }
        helix_stdx::env::set_current_working_dir(&root)?;
        Ok(Self {
            root,
            config: test_config(),
            _dir: dir,
            _guard: guard,
        })
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn app(&self) -> anyhow::Result<Application> {
        let config = helix_term::config::Config {
            editor: self.config.editor.clone(),
            keys: self.config.keys.clone(),
            ..Default::default()
        };
        AppBuilder::new().with_config(config).build()
    }

    /// Runs the steps and quits.
    async fn run(&self, steps: &[(&str, Check<'_>)]) -> anyhow::Result<()> {
        let mut inputs: Vec<(Option<&str>, Option<Check>)> = steps
            .iter()
            .map(|&(keys, check)| (Some(keys), Some(check)))
            .collect();
        inputs.push((Some("<esc><esc>:qa!<ret>"), None));
        test_key_sequences(&mut self.app()?, inputs, true).await
    }

    /// Every file with its content, and every directory with a slash.
    fn tree(&self) -> Vec<String> {
        fn visit(dir: &Path, root: &Path, all: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                if path.is_dir() {
                    all.push(format!("{name}/"));
                    visit(&path, root, all);
                } else {
                    let content = fs::read_to_string(&path).unwrap();
                    all.push(format!("{name}={}", content.trim_end()));
                }
            }
        }
        let mut all = Vec::new();
        visit(&self.root, &self.root, &mut all);
        all.sort();
        all
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // the directory is removed next
        let _ = helix_stdx::env::set_current_working_dir(env!("CARGO_MANIFEST_DIR"));
    }
}

fn listing(app: &Application) -> Option<&Document> {
    app.editor.documents().find(|doc| doc.is_file_tree())
}

fn listing_text(app: &Application) -> String {
    listing(app).expect("no file tree").text().to_string()
}

fn status(app: &Application) -> String {
    let status = app.editor.get_status();
    status.map_or_else(String::new, |(text, _)| text.to_string())
}

fn is_tree_focused(app: &Application) -> bool {
    doc!(app.editor).is_file_tree()
}

fn file_name(app: &Application) -> Option<String> {
    let name = doc!(app.editor).path()?.file_name()?;
    Some(name.to_string_lossy().into_owned())
}

fn split_area(app: &Application) -> Rect {
    let view = app.editor.tree.focused_split().unwrap();
    app.editor.tree.get(view).area
}

/// The line that the cursor is on.
fn current_line(app: &Application) -> String {
    let (view, doc) = current_ref!(app.editor);
    let text = doc.text().slice(..);
    let line = doc.selection(view.id).primary().cursor_line(text);
    text.line(line).to_string().trim_end().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn is_a_buffer_in_a_pane() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    sandbox
        .run(&[
            ("<space>E", &|app| {
                assert!(is_tree_focused(app));
                assert_eq!(listing_text(app), "a/\nb/\nx\ny\nz\n");
                assert_eq!((split_area(app).x, split_area(app).width), (30, 90));
                assert_eq!(view!(app.editor).area.width, 29);
                assert!(!listing(app).unwrap().is_modified());
            }),
            // it stays open without the focus
            ("<C-w>lihello<esc>", &|app| {
                assert!(!is_tree_focused(app));
                assert!(doc!(app.editor).text().to_string().starts_with("hello"));
                assert_eq!(split_area(app).x, 30);
            }),
            ("<space>E", &|app| {
                assert!(listing(app).is_none());
                assert_eq!((split_area(app).x, split_area(app).width), (0, 120));
            }),
        ])
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn position_and_width() -> anyhow::Result<()> {
    let mut sandbox = Sandbox::new(FILES).await?;
    for (position, width, expected) in [
        (FileTreePosition::Right, 40, (0, 80)),
        (FileTreePosition::Left, 1000, (100, 20)),
    ] {
        sandbox.config.editor.file_tree = FileTreeConfig { position, width };
        sandbox
            .run(&[("<space>E", &|app| {
                assert_eq!((split_area(app).x, split_area(app).width), expected);
            })])
            .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn open_files_and_directories() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    sandbox
        .run(&[
            ("<space>E<ret>", &|app| {
                assert_eq!(listing_text(app), "a/\n  one\n  two\nb/\nx\ny\nz\n");
                assert!(!listing(app).unwrap().is_modified());
            }),
            ("jj-", &|app| assert_eq!(current_line(app), "a/")),
            ("<ret>", &|app| {
                assert_eq!(listing_text(app), "a/\nb/\nx\ny\nz\n");
                assert!(!listing(app).unwrap().is_modified());
            }),
            ("<ret>/two<ret><ret>", &|app| {
                assert_eq!(file_name(app).as_deref(), Some("two"));
                assert_eq!(app.editor.tree.traverse().count(), 1);
            }),
            // the tree keeps its place
            ("<C-w>e", &|app| assert_eq!(current_line(app), "  two")),
            ("k<C-w>v", &|app| {
                assert_eq!(file_name(app).as_deref(), Some("one"));
                assert_eq!(app.editor.tree.traverse().count(), 2);
            }),
            // it's closed and opens at the current file
            ("<space>E<space>E", &|app| {
                assert!(is_tree_focused(app));
                assert_eq!(current_line(app), "  one");
            }),
            // pickers and commands open files beside it
            (":o b/three<ret>", &|app| {
                assert_eq!(file_name(app).as_deref(), Some("three"));
                assert!(listing(app).is_some());
            }),
        ])
        .await?;
    assert_eq!(sandbox.tree().len(), 8);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_are_applied_after_confirmation() -> anyhow::Result<()> {
    for (name, keys, expected) in [
        (
            "several cursors",
            "jjCCA.md<esc>",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "x.md=x",
                "y.md=y",
                "z.md=z",
            ][..],
        ),
        (
            "select and change",
            "%s^[xyz]$<ret>inew-<esc>",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "new-x=x",
                "new-y=y",
                "new-z=z",
            ],
        ),
        (
            "change the whole name",
            "/x<ret>cwhy<esc>",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "why=x",
                "y=y",
                "z=z",
            ],
        ),
        (
            "swap",
            "/x<ret>ry/y<ret>rx",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "x=y",
                "y=x",
                "z=z",
            ],
        ),
        (
            "create",
            "geonew/deep/file<ret>dir/<esc>",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "dir/",
                "new/",
                "new/deep/",
                "new/deep/file=",
                "x=x",
                "y=y",
                "z=z",
            ],
        ),
        (
            "delete",
            "/x<ret>xxd",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "z=z",
            ],
        ),
        (
            "delete a directory",
            "xd",
            &["b/", "b/three=b/three", "x=x", "y=y", "z=z"],
        ),
        (
            "move into a directory",
            "/x<ret>xdggjpI  <esc>",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "b/x=x",
                "y=y",
                "z=z",
            ],
        ),
        (
            "move out of a directory",
            "<ret>jxdGep<lt>",
            &[
                "a/",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "one=a/one",
                "x=x",
                "y=y",
                "z=z",
            ],
        ),
        (
            "copy",
            "/x<ret>xypA2<esc>",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "x2=x",
                "x=x",
                "y=y",
                "z=z",
            ],
        ),
        (
            "copy a directory",
            "xypgha2<esc>",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "a2/",
                "a2/one=a/one",
                "a2/two=a/two",
                "b/",
                "b/three=b/three",
                "x=x",
                "y=y",
                "z=z",
            ],
        ),
        // what is collapsed isn't deleted, and edits elsewhere stay
        (
            "collapsed directories",
            "<ret>/x<ret>rwgg<ret>jrc",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "c/",
                "c/three=b/three",
                "w=x",
                "y=y",
                "z=z",
            ],
        ),
        (
            "undo and redo",
            "/x<ret>xdxduU<esc>u",
            &[
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "b/",
                "b/three=b/three",
                "y=y",
                "z=z",
            ],
        ),
    ] {
        let sandbox = Sandbox::new(FILES).await?;
        let before = sandbox.tree();
        sandbox
            .run(&[
                (&format!("<space>E{keys}"), &|app| {
                    assert!(listing(app).unwrap().is_modified(), "{name}");
                    assert_eq!(sandbox.tree(), before, "{name}");
                }),
                // neither of these is a yes
                (":w<ret><ret><space>", &|app| {
                    assert_eq!(sandbox.tree(), before, "{name}: {}", status(app));
                }),
                ("y", &|app| {
                    assert_eq!(sandbox.tree(), expected, "{name}: {}", status(app));
                    assert!(status(app).starts_with("Made"), "{name}: {}", status(app));
                    assert!(!listing(app).unwrap().is_modified(), "{name}");
                }),
                // the changes are on the disk, so there is nothing to undo
                ("u:w<ret>", &|app| {
                    assert_eq!(status(app), "The file tree has no changes", "{name}");
                    assert_eq!(sandbox.tree(), expected, "{name}");
                }),
            ])
            .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_keeps_the_edits() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    let before = sandbox.tree();
    for answer in ["n", "<esc>", "q"] {
        sandbox
            .run(&[
                (&format!("<space>Exd:w<ret>{answer}"), &|app| {
                    assert_eq!(sandbox.tree(), before);
                    assert_eq!(listing_text(app), "b/\nx\ny\nz\n");
                    assert!(listing(app).unwrap().is_modified());
                }),
                ("u", &|app| {
                    assert_eq!(listing_text(app), "a/\nb/\nx\ny\nz\n");
                    assert!(!listing(app).unwrap().is_modified());
                }),
            ])
            .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_asks_about_changes() -> anyhow::Result<()> {
    for close in [
        ":q<ret>", "<C-w>q", "<space>E", ":bc<ret>", ":wq<ret>", ":x<ret>",
    ] {
        let sandbox = Sandbox::new(FILES).await?;
        let before = sandbox.tree();
        sandbox
            .run(&[
                // without changes it just closes
                (&format!("<space>E{close}"), &|app| {
                    assert!(listing(app).is_none(), "{close}");
                }),
                (&format!("<space>E/x<ret>xd{close}"), &|app| {
                    assert!(listing(app).unwrap().is_modified(), "{close}");
                }),
                ("n", &|app| {
                    assert!(listing(app).unwrap().is_modified(), "{close}");
                }),
                (&format!("{close}d"), &|app| {
                    assert!(listing(app).is_none(), "{close}");
                    assert_eq!(sandbox.tree(), before, "{close}");
                }),
                (&format!("<space>E/x<ret>xd{close}y"), &|app| {
                    assert!(listing(app).is_none(), "{close}");
                    assert!(!sandbox.path("x").exists(), "{close}");
                    assert_eq!(sandbox.tree().len(), before.len() - 1, "{close}");
                }),
            ])
            .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_and_saving_all_leave_changes_alone() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    let before = sandbox.tree();
    for focus in ["", "<C-w>l"] {
        for command in ["qa", "wa", "wqa", "wqa!", "q"] {
            // `:q` in the pane only closes that
            if command == "q" && focus.is_empty() {
                continue;
            }
            sandbox
                .run(&[(&format!("<space>Exd{focus}:{command}<ret>"), &|app| {
                    assert!(listing(app).unwrap().is_modified(), "{command}");
                    assert!(app.editor.is_err(), "{command}");
                    assert_eq!(sandbox.tree(), before, "{command}");
                })])
                .await?;
        }
    }
    // the same commands quit without changes
    for command in ["qa", "wqa", "q"] {
        let keys = format!("<space>E<C-w>l:{command}<ret>");
        test_key_sequence(&mut sandbox.app()?, Some(&keys), None, true).await?;
    }
    test_key_sequence(&mut sandbox.app()?, Some("<space>Exd:qa!<ret>"), None, true).await?;
    assert_eq!(sandbox.tree(), before);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicts() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    let before = sandbox.tree();
    for (keys, error) in [
        ("/x<ret>ry:w<ret>", "Line 4: y is listed twice"),
        ("geo../out<esc>:w<ret>", "Line 6: ../out isn't a valid name"),
        (
            "/x<ret>A/<esc>:w<ret>",
            "Line 3: x is a file, not a directory",
        ),
        (
            ":w foo<ret>",
            "'write': The file tree can't be written to a file",
        ),
    ] {
        sandbox
            .run(&[(&format!("<space>E{keys}"), &|app| {
                assert_eq!(status(app), error);
                assert_eq!(sandbox.tree(), before);
            })])
            .await?;
    }

    // a file that appeared, and one that is gone
    sandbox
        .run(&[
            ("<space>E/x<ret>rw", &|_| {
                fs::write(sandbox.path("w"), "new").unwrap();
            }),
            (":w<ret>", &|app| {
                assert_eq!(status(app), "w already exists");
                fs::remove_file(sandbox.path("w")).unwrap();
            }),
            // while the popup is open
            (":w<ret>", &|_| {
                fs::write(sandbox.path("w"), "new").unwrap();
            }),
            ("y", &|app| {
                assert_eq!(status(app), "w already exists");
                assert!(listing(app).unwrap().is_modified());
                assert_eq!(fs::read_to_string(sandbox.path("w")).unwrap(), "new");
                assert_eq!(fs::read_to_string(sandbox.path("x")).unwrap(), "x");
                fs::remove_file(sandbox.path("w")).unwrap();
                fs::remove_file(sandbox.path("x")).unwrap();
            }),
            (":w<ret>", &|app| {
                assert_eq!(status(app), "x doesn't exist anymore");
                fs::write(sandbox.path("x"), "x").unwrap();
            }),
            // more would be deleted than what was confirmed
            ("uggxd:w<ret>", &|_| {
                fs::write(sandbox.path("a/three"), "").unwrap();
            }),
            ("y", &|app| {
                assert!(status(app).contains("changed in the meantime"));
                assert!(sandbox.path("a/three").exists());
                fs::remove_file(sandbox.path("a/three")).unwrap();
            }),
        ])
        .await?;
    assert_eq!(sandbox.tree(), before);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn buffers_follow_their_files() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    let paths = |app: &Application| {
        let mut paths: Vec<_> = app
            .editor
            .documents()
            .filter_map(|doc| doc.path()?.strip_prefix(&sandbox.root).ok())
            .map(|path| path.to_str().unwrap().replace('\\', "/"))
            .collect();
        paths.sort();
        paths
    };
    sandbox
        .run(&[
            (
                ":o a/one<ret>inew <esc>:o x<ret>:o y<ret>inew <esc>",
                &|app| assert_eq!(paths(app), ["a/one", "x", "y"]),
            ),
            // rename a directory with an unsaved buffer, and swap two files
            ("<C-w>eggrc/^x$<ret>ry/^y$<ret>rx:w<ret>y", &|app| {
                assert_eq!(paths(app), ["c/one", "x", "y"], "{}", status(app));
                let y = app.editor.document_by_path(sandbox.path("x")).unwrap();
                assert!(y.text().to_string().starts_with("new y"));
                assert!(y.is_modified());
            }),
            (":wa<ret>", &|_| {
                assert_eq!(
                    fs::read_to_string(sandbox.path("c/one")).unwrap().trim(),
                    "new a/one"
                );
                assert_eq!(
                    fs::read_to_string(sandbox.path("x")).unwrap().trim(),
                    "new y"
                );
                assert_eq!(fs::read_to_string(sandbox.path("y")).unwrap(), "x");
            }),
            // an unsaved buffer stays when its file is deleted
            (
                "<C-w>l:o z<ret>iunsaved <esc><C-w>e/^z$<ret>xd:w<ret>y",
                &|app| {
                    assert!(!sandbox.path("z").exists(), "{}", status(app));
                    let z = app.editor.document_by_path(sandbox.path("z")).unwrap();
                    assert!(z.text().to_string().starts_with("unsaved z"));
                    assert!(z.is_modified());
                },
            ),
            // and another file can't take its place
            ("/^x$<ret>rz:w<ret>", &|app| {
                assert!(status(app).contains("unsaved changes"), "{}", status(app));
                assert!(sandbox.path("x").exists());
            }),
        ])
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn does_not_show_up_as_a_buffer() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    sandbox
        .run(&[
            (":o x<ret>:o y<ret><space>Egn", &|app| {
                assert!(!is_tree_focused(app));
                assert_eq!(file_name(app).as_deref(), Some("x"));
            }),
            ("gngngn", &|app| assert!(!is_tree_focused(app))),
            // the last buffer is replaced, and the pane stays
            (":bca<ret>", &|app| {
                assert!(!is_tree_focused(app));
                assert_eq!(app.editor.documents().count(), 2);
                assert_eq!(app.editor.tree.traverse().count(), 1);
                assert!(listing(app).is_some());
            }),
            (":o x<ret>:o y<ret>:vs<ret><C-w>e:bco<ret>", &|app| {
                assert!(is_tree_focused(app));
                assert_eq!(app.editor.documents().count(), 2);
            }),
            ("<C-w>o", &|app| {
                assert_eq!(app.editor.tree.traverse().count(), 1);
                assert!(listing(app).is_some());
            }),
            ("<C-w>l:bc<ret>", &|app| {
                assert!(!is_tree_focused(app));
                assert!(listing(app).is_some());
            }),
        ])
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn window_keys() -> anyhow::Result<()> {
    let mut sandbox = Sandbox::new(FILES).await?;
    for (position, keys, is_focused) in [
        (FileTreePosition::Left, "<C-w>l", false),
        (FileTreePosition::Left, "<C-w>h", true),
        (FileTreePosition::Left, "<C-w>j", true),
        (FileTreePosition::Left, "<C-w>w", false),
        (FileTreePosition::Left, "<C-w>w<C-w>w", true),
        (FileTreePosition::Left, "<C-w>l<C-w>h", true),
        (FileTreePosition::Left, "<C-w>l<C-w>e", true),
        (FileTreePosition::Right, "<C-w>h", false),
        (FileTreePosition::Right, "<C-w>l", true),
        (FileTreePosition::Right, "<C-w>h<C-w>l", true),
        (FileTreePosition::Left, "<C-w>q", false),
    ] {
        sandbox.config.editor.file_tree = FileTreeConfig {
            position,
            width: 30,
        };
        sandbox
            .run(&[(&format!("<space>E{keys}"), &|app| {
                assert_eq!(is_tree_focused(app), is_focused, "{position:?} {keys}");
                assert_eq!(app.editor.mode(), Mode::Normal);
                assert_eq!(app.editor.tree.traverse().count(), 1);
            })])
            .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn picks_up_new_files_on_focus() -> anyhow::Result<()> {
    let sandbox = Sandbox::new(FILES).await?;
    sandbox
        .run(&[
            ("<space>Ejj<C-w>l", &|_| {
                fs::write(sandbox.path("c"), "").unwrap();
            }),
            ("<C-w>h", &|app| {
                assert!(is_tree_focused(app));
                assert_eq!(status(app), "");
                assert_eq!(listing_text(app), "a/\nb/\nc\nx\ny\nz\n");
                assert_eq!(current_line(app), "x");
                fs::write(sandbox.path("d"), "").unwrap();
            }),
            (":reload<ret>", &|app| {
                assert_eq!(listing_text(app), "a/\nb/\nc\nd\nx\ny\nz\n");
                fs::remove_file(sandbox.path("d")).unwrap();
            }),
            // but not while there are changes
            ("rw<C-w>l<C-w>h:reload<ret>", &|app| {
                assert_eq!(listing_text(app), "a/\nb/\nc\nd\nw\ny\nz\n");
                assert!(app.editor.is_err());
            }),
            // what was added to a closed directory is shown afterwards
            ("uggo<tab>new<esc>:w<ret>y", &|app| {
                assert_eq!(
                    listing_text(app),
                    "a/\n  new\n  one\n  two\nb/\nc\nx\ny\nz\n"
                );
                assert_eq!(current_line(app), "  new");
            }),
        ])
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_save_does_not_apply_changes() -> anyhow::Result<()> {
    let mut sandbox = Sandbox::new(FILES).await?;
    sandbox.config.editor.auto_save.after_delay.enable = true;
    sandbox.config.editor.auto_save.after_delay.timeout = 1;
    let before = sandbox.tree();
    sandbox
        .run(&[("<space>Exd", &|app| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(listing(app).unwrap().is_modified());
            assert_eq!(sandbox.tree(), before);
        })])
        .await?;
    assert_eq!(sandbox.tree(), before);
    Ok(())
}

#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread")]
async fn mouse() -> anyhow::Result<()> {
    use termina::event::{Event, Modifiers, MouseButton, MouseEvent, MouseEventKind};

    const LEFT: MouseButton = MouseButton::Left;
    let sandbox = Sandbox::new(FILES).await?;
    let mut app = sandbox.app()?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut rx = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
    for key in helix_view::input::parse_macro("ihello world<esc><space>E")? {
        tx.send(Ok(Event::Key(key.into())))?;
    }
    app.event_loop_until_idle(&mut rx).await;

    let send = async |app: &mut Application, kind, column, row| {
        let event = MouseEvent {
            kind,
            column,
            row,
            modifiers: Modifiers::NONE,
        };
        app.handle_terminal_events(Ok(Event::Mouse(event))).await;
    };
    // a click only moves the cursor, so that text can be edited
    send(&mut app, MouseEventKind::Down(LEFT), 1, 3).await;
    send(&mut app, MouseEventKind::Up(LEFT), 1, 3).await;
    assert!(is_tree_focused(&app));
    assert_eq!(current_line(&app), "y");
    // a double click opens
    for _ in 0..2 {
        send(&mut app, MouseEventKind::Down(LEFT), 1, 0).await;
        send(&mut app, MouseEventKind::Up(LEFT), 1, 0).await;
    }
    assert_eq!(listing_text(&app), "a/\n  one\n  two\nb/\nx\ny\nz\n");

    // a click in the editor lands on the text under the mouse
    let split = app
        .editor
        .tree
        .get(app.editor.tree.focused_split().unwrap());
    let x = split.inner_area(&app.editor.documents[&split.doc]).x;
    send(&mut app, MouseEventKind::Down(LEFT), x + 4, 0).await;
    send(&mut app, MouseEventKind::Up(LEFT), x + 4, 0).await;
    assert!(!is_tree_focused(&app));
    let (view, doc) = current_ref!(app.editor);
    assert_eq!(doc.selection(view.id).primary().from(), 4);
    Ok(())
}
