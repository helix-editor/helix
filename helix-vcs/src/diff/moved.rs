use std::collections::HashMap;
use std::ops::Range;

use helix_core::RopeSlice;
use imara_diff::{Hunk, InternedInput, Interner, Token};

pub(super) fn find_moved_hunks(
    input: &InternedInput<RopeSlice>,
    hunks: &[Hunk],
    moved: &mut Vec<bool>,
) {
    if !hunks
        .iter()
        .any(|hunk| hunk.is_pure_insertion() && hunk.after.len() >= 2)
    {
        return;
    }

    let removals: HashMap<_, _> = hunks
        .iter()
        .enumerate()
        .filter(|(_, hunk)| hunk.is_pure_removal())
        .filter_map(|(index, hunk)| {
            move_key(lines_in(&input.before, &hunk.before), &input.interner).map(|key| (key, index))
        })
        .collect();
    if removals.is_empty() {
        return;
    }

    let mut counts = None;
    for (index, hunk) in hunks
        .iter()
        .enumerate()
        .filter(|(_, h)| h.is_pure_insertion())
    {
        let Some(key) = move_key(lines_in(&input.after, &hunk.after), &input.interner) else {
            continue;
        };
        let Some(&source) = removals.get(&key) else {
            continue;
        };

        let counts = counts.get_or_insert_with(|| {
            let mut counts = vec![0_u8; input.interner.num_tokens() as usize];
            let changed_after = hunks
                .iter()
                .flat_map(|hunk| lines_in(&input.after, &hunk.after));
            for token in input.before.iter().chain(changed_after) {
                let count = &mut counts[token.0 as usize];
                *count = count.saturating_add(1);
            }
            counts
        });

        // A matched line is counted once in the base removal and once in the
        // buffer insertion. Any unchanged copy would also occur in the base.
        // Thus a count of two identifies an unambiguous anchor for the block.
        if key.0.iter().any(|token| {
            counts[token.0 as usize] == 2
                && !input.interner[*token].chars().all(char::is_whitespace)
        }) {
            moved.resize(hunks.len(), false);
            moved[source] = true;
            moved[index] = true;
        }
    }
}

fn lines_in<'a>(lines: &'a [Token], range: &Range<u32>) -> &'a [Token] {
    &lines[range.start as usize..range.end as usize]
}

/// The indentation heuristic can attach a blank separator to either end of a
/// hunk. Include the total length so extra blank lines remain ordinary edits.
fn move_key<'a>(
    lines: &'a [Token],
    interner: &Interner<RopeSlice>,
) -> Option<(&'a [Token], usize)> {
    if lines.len() < 2 {
        return None;
    }

    let is_content = |token: &Token| !interner[*token].chars().all(char::is_whitespace);
    let start = lines.iter().position(is_content)?;
    let end = lines.iter().rposition(is_content)? + 1;
    (end - start >= 2).then_some((&lines[start..end], lines.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use helix_core::Rope;

    #[test]
    fn a_copy_in_a_replacement_makes_the_move_ambiguous() {
        let before = Rope::from_str("moved one\nmoved two\nfirst gap\nold\nsecond gap\ntail\n");
        let after = Rope::from_str(
            "first gap\nmoved one\nmoved two\nsecond gap\nmoved one\nmoved two\ntail\n",
        );
        let mut input = InternedInput {
            before: Vec::new(),
            after: Vec::new(),
            interner: Interner::new(0),
        };
        input.update_before(before.lines());
        input.update_after(after.lines());
        let hunks = [
            Hunk {
                before: 0..2,
                after: 0..0,
            },
            Hunk {
                before: 3..4,
                after: 1..3,
            },
            Hunk {
                before: 5..5,
                after: 4..6,
            },
        ];
        let mut moved = Vec::new();
        find_moved_hunks(&input, &hunks, &mut moved);
        assert!(moved.is_empty());
    }
}
