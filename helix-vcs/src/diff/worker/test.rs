use std::sync::Arc;

use helix_core::Rope;
use tokio::task::JoinHandle;

use crate::diff::{DiffHandle, DiffInner, Hunk, MAX_DIFF_LINES};

impl DiffHandle {
    fn new_test(diff_base: &str, doc: &str) -> (DiffHandle, JoinHandle<()>) {
        DiffHandle::new_with_handle(Rope::from_str(diff_base), Rope::from_str(doc))
    }
    async fn into_diff(self, handle: JoinHandle<()>) -> Vec<Hunk> {
        let diff = self.into_snapshot(handle).await;
        assert!(diff.moved_hunks.is_empty());
        diff.hunks
    }

    async fn into_snapshot(self, handle: JoinHandle<()>) -> DiffInner {
        let diff = self.diff;
        // dropping the channel terminates the task
        drop(self.channel);
        handle.await.unwrap();
        Arc::try_unwrap(diff).unwrap().into_inner()
    }
}

#[tokio::test]
async fn append_line() {
    let (differ, handle) = DiffHandle::new_test("foo\n", "foo\nbar\n");
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[Hunk {
            before: 1..1,
            after: 1..2
        }]
    )
}

#[tokio::test]
async fn prepend_line() {
    let (differ, handle) = DiffHandle::new_test("foo\n", "bar\nfoo\n");
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[Hunk {
            before: 0..0,
            after: 0..1
        }]
    )
}

#[tokio::test]
async fn modify() {
    let (differ, handle) = DiffHandle::new_test("foo\nbar\n", "foo bar\nbar\n");
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[Hunk {
            before: 0..1,
            after: 0..1
        }]
    )
}

#[tokio::test]
async fn delete_line() {
    let (differ, handle) = DiffHandle::new_test("foo\nfoo bar\nbar\n", "foo\nbar\n");
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[Hunk {
            before: 1..2,
            after: 1..1
        }]
    )
}

#[tokio::test]
async fn delete_line_and_modify() {
    let (differ, handle) = DiffHandle::new_test("foo\nbar\ntest\nfoo", "foo\ntest\nfoo bar");
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[
            Hunk {
                before: 1..2,
                after: 1..1
            },
            Hunk {
                before: 3..4,
                after: 2..3
            },
        ]
    )
}

#[tokio::test]
async fn add_use() {
    let (differ, handle) = DiffHandle::new_test(
        "use ropey::Rope;\nuse tokio::task::JoinHandle;\n",
        "use ropey::Rope;\nuse ropey::RopeSlice;\nuse tokio::task::JoinHandle;\n",
    );
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[Hunk {
            before: 1..1,
            after: 1..2
        },]
    )
}

#[tokio::test]
async fn update_document() {
    let (differ, handle) = DiffHandle::new_test("foo\nbar\ntest\nfoo", "foo\nbar\ntest\nfoo");
    differ.update_document(Rope::from_str("foo\ntest\nfoo bar"), false);
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[
            Hunk {
                before: 1..2,
                after: 1..1
            },
            Hunk {
                before: 3..4,
                after: 2..3
            },
        ]
    )
}

#[tokio::test]
async fn update_base() {
    let (differ, handle) = DiffHandle::new_test("foo\ntest\nfoo bar", "foo\ntest\nfoo bar");
    differ.update_diff_base(Rope::from_str("foo\nbar\ntest\nfoo"));
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(
        &line_diffs,
        &[
            Hunk {
                before: 1..2,
                after: 1..1
            },
            Hunk {
                before: 3..4,
                after: 2..3
            },
        ]
    )
}

const MOVED_BLOCK: &str = "fn job() -> i32 {\n    42\n}\n";
const CONTEXT: &str = "\
fn check() {
    check_runtime();
    check_config();
    read_state();
}

fn report() {
    let output = prepare_output();
    write_output(output);
    flush_output();
}
";

fn moved_block_fixture() -> (String, String) {
    (
        format!("{MOVED_BLOCK}\n{CONTEXT}"),
        format!("{CONTEXT}\n{MOVED_BLOCK}").replace("check_config", "check_flags"),
    )
}

#[tokio::test]
async fn moved_block_with_separator_and_unrelated_edit() {
    let (before, after) = moved_block_fixture();
    let (differ, handle) = DiffHandle::new_test(&before, &after);
    let snapshot = differ.into_snapshot(handle).await;
    assert_eq!(snapshot.moved_hunks, [true, false, true]);
}

#[tokio::test]
async fn unchanged_duplicate_makes_move_ambiguous() {
    let (mut before, mut after) = moved_block_fixture();
    let tail = format!("\nfn finish() {{\n    flush_output();\n}}\n\n{MOVED_BLOCK}");
    before.push_str(&tail);
    after.push_str(&tail);
    let (differ, handle) = DiffHandle::new_test(&before, &after);
    let snapshot = differ.into_snapshot(handle).await;
    assert!(snapshot.hunks[0].is_pure_removal());
    assert!(snapshot.hunks[2].is_pure_insertion());
    assert_eq!(
        snapshot.hunks[0].before.len(),
        snapshot.hunks[2].after.len()
    );
    assert!(snapshot.moved_hunks.is_empty());
}

#[tokio::test]
async fn editing_the_destination_clears_the_move() {
    let (before, after) = moved_block_fixture();
    let (differ, handle) = DiffHandle::new_test(&before, &after);
    differ.update_document(Rope::from_str(&after.replace("42", "41")), false);
    let line_diffs = differ.into_diff(handle).await;
    assert_eq!(line_diffs.len(), 3);
}

#[tokio::test]
async fn extra_blank_at_the_destination_keeps_ordinary_markers() {
    let (before, after) = moved_block_fixture();
    let after = after.replace("\nfn job", "\n\nfn job");
    let (differ, handle) = DiffHandle::new_test(&before, &after);
    let line_diffs = differ.into_diff(handle).await;
    assert!(line_diffs[0].is_pure_removal());
    assert!(line_diffs[2].is_pure_insertion());
    assert_eq!(line_diffs[0].before.len() + 1, line_diffs[2].after.len());
}

#[tokio::test]
async fn oversized_update_clears_the_diff() {
    let (before, after) = moved_block_fixture();
    let (differ, handle) = DiffHandle::new_test(&before, &after);
    differ.update_document(Rope::from_str(&"\n".repeat(MAX_DIFF_LINES)), false);
    assert!(differ.into_diff(handle).await.is_empty());
}
