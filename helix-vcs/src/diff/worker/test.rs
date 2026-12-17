use std::sync::Arc;

use helix_core::Rope;
use parking_lot::RwLock;
use tokio::task::JoinHandle;

use crate::diff::{Diff, DiffHandle, DiffInner, Hunk};

impl DiffHandle {
    fn new_test(diff_base: &str, doc: &str) -> (DiffHandle, JoinHandle<()>) {
        DiffHandle::new_with_handle(Rope::from_str(diff_base), Rope::from_str(doc))
    }

    async fn finish(self, handle: JoinHandle<()>) -> Arc<RwLock<DiffInner>> {
        // dropping the channel terminates the task
        drop(self.channel);
        handle.await.unwrap();
        self.diff
    }

    async fn into_diff(self, handle: JoinHandle<()>) -> Vec<Hunk> {
        self.finish(handle).await.read().hunks.clone()
    }
}

#[tokio::test]
async fn line_stats() {
    for (before, after, expected) in [
        ("a\n", "a\n", (0, 0, 0)),
        ("", "foo", (1, 0, 0)),
        ("a", "a\n", (0, 1, 0)),
        ("a\nb\n", "a\nx", (0, 1, 0)),
        ("a\n", "a\n\n", (1, 0, 0)),
        ("a\r\nb\r\n", "a\r\n", (0, 0, 1)),
        ("a\nb\nc\nd\n", "x\ny\nz\nb\nw\n", (2, 2, 1)),
    ] {
        let (differ, handle) = DiffHandle::new_test(before, after);
        // Prime the cache before the worker publishes its first diff.
        differ.load().line_stats();
        let result = differ.finish(handle).await;

        let mut diff = Diff {
            diff: result.read(),
            inverted: false,
        };
        assert_eq!(diff.line_stats(), expected, "{before:?} -> {after:?}");
        diff.inverted = true;
        let (added, modified, deleted) = expected;
        assert_eq!(diff.line_stats(), (deleted, modified, added));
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
