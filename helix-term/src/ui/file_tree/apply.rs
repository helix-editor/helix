//! Checks the changes to the file tree and makes them on the disk.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use super::listing::Op;

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn ancestors_below<'a>(path: &'a Path, root: &'a Path) -> impl Iterator<Item = &'a Path> {
    path.ancestors().take_while(move |path| *path != root)
}

/// The changes of a set by the paths that they affect.
struct Effects<'a> {
    root: &'a Path,
    targets: HashMap<&'a Path, &'a Op>,
    /// What is no longer in its place once everything that is moved or deleted was taken away.
    vacated: HashSet<&'a Path>,
}

impl<'a> Effects<'a> {
    fn new(ops: &'a [Op], root: &'a Path) -> Self {
        Self {
            root,
            targets: ops
                .iter()
                .filter_map(|op| Some((op.target()?, op)))
                .collect(),
            vacated: ops
                .iter()
                .filter(|op| !matches!(op, Op::Copy { .. }))
                .filter_map(Op::source)
                .collect(),
        }
    }

    /// What is on the disk now that will be at `path`, aside from a change that targets `path`
    /// itself.
    fn occupant(&self, path: &Path) -> Option<PathBuf> {
        let above = ancestors_below(path, self.root)
            .skip(1)
            .find_map(|above| Some((above, *self.targets.get(above)?)));
        let (current, top, is_copy) = match above {
            Some((_, Op::Create { .. } | Op::Delete { .. })) => return None,
            Some((above, op @ (Op::Move { from, .. } | Op::Copy { from, .. }))) => (
                from.join(path.strip_prefix(above).unwrap()),
                from.as_path(),
                matches!(op, Op::Copy { .. }),
            ),
            None => (path.to_path_buf(), self.root, false),
        };
        let is_vacated =
            !is_copy && ancestors_below(&current, top).any(|path| self.vacated.contains(path));
        (!is_vacated && exists(&current)).then_some(current)
    }
}

/// Checks that all changes can be made. Nothing is changed on the disk.
pub fn validate(ops: &[Op], root: &Path) -> Result<(), String> {
    let show = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    let canonical_root = root
        .canonicalize()
        .map_err(|err| format!("Unable to read {}: {err}", root.display()))?;
    let is_inside = |path: &Path| {
        path.ancestors()
            .find(|path| exists(path))
            .and_then(|path| path.canonicalize().ok())
            .is_some_and(|path| path.starts_with(&canonical_root))
    };
    let effects = Effects::new(ops, root);

    for op in ops {
        if let Some(from) = op.source() {
            if !exists(from) {
                return Err(format!("{} doesn't exist anymore", show(from)));
            }
            if from.is_dir() != op.is_dir() {
                return Err(format!("{} changed on the disk", show(from)));
            }
            // only the directory counts, as the entry itself may be a symlink
            if !from.parent().is_some_and(is_inside) {
                return Err(format!(
                    "{} is in a directory outside of the file tree",
                    show(from)
                ));
            }
        }
        let Some(to) = op.target() else {
            continue;
        };
        if let Some(from) = op.source() {
            if op.is_dir() && to != from && to.starts_with(from) {
                return Err(format!("{} can't be put into itself", show(from)));
            }
        }
        if let Some(occupant) = effects.occupant(to) {
            // where case is ignored, changing the case finds the entry itself
            let is_itself = matches!(op, Op::Move { from, .. }
                if from.canonicalize().is_ok_and(|from| occupant.canonicalize().is_ok_and(|other| from == other))
                    && from.to_string_lossy().to_lowercase() == occupant.to_string_lossy().to_lowercase());
            if !is_itself {
                return Err(format!("{} already exists", show(to)));
            }
        }
        for above in ancestors_below(to, root).skip(1) {
            let is_directory = match effects.targets.get(above) {
                Some(op) => op.is_dir(),
                None => match effects.occupant(above) {
                    Some(current) if !current.is_dir() => false,
                    Some(current) if !is_inside(&current) => {
                        return Err(format!("{} is outside of the file tree", show(to)))
                    }
                    _ => true,
                },
            };
            if !is_directory {
                return Err(format!("{} isn't a directory", show(above)));
            }
        }
    }
    Ok(())
}

/// The number of entries in a directory and the directories below it.
pub fn count_entries(path: &Path) -> usize {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            1 + if is_dir {
                count_entries(&entry.path())
            } else {
                0
            }
        })
        .sum()
}

/// Copies a file or directory. Symlinks are copied, not followed.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        let target = fs::read_link(from)?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, to);
        #[cfg(windows)]
        return if from.is_dir() {
            std::os::windows::fs::symlink_dir(target, to)
        } else {
            std::os::windows::fs::symlink_file(target, to)
        };
    } else if kind.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        fs::set_permissions(to, from.metadata()?.permissions())
    } else if kind.is_file() {
        fs::copy(from, to).map(drop)
    } else {
        Err(io::Error::other("it's not a regular file"))
    }
}

/// Removes a file or directory. Symlinks are removed, not followed.
fn remove(path: &Path) -> io::Result<()> {
    let kind = path.symlink_metadata()?.file_type();
    if kind.is_dir() {
        return fs::remove_dir_all(path);
    }
    fs::remove_file(path).or_else(|err| {
        // a symlink to a directory on windows
        if kind.is_symlink() {
            fs::remove_dir(path)
        } else {
            Err(err)
        }
    })
}

enum Step {
    Renamed { from: PathBuf, to: PathBuf },
    Created(PathBuf),
}

/// What was done so far, to take it back if something fails.
struct Journal {
    /// Holds what is moved, copied and deleted until everything else is done.
    staging: PathBuf,
    steps: Vec<Step>,
}

impl Journal {
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        // A rename would replace a file that appeared in the meantime.
        if exists(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)?;
        self.steps.push(Step::Renamed {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
        });
        Ok(())
    }

    fn create_dir(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)?;
        self.steps.push(Step::Created(path.to_path_buf()));
        Ok(())
    }

    fn create_file(&mut self, path: &Path) -> io::Result<()> {
        fs::File::create_new(path)?;
        self.steps.push(Step::Created(path.to_path_buf()));
        Ok(())
    }

    fn create_parents(&mut self, path: &Path) -> io::Result<()> {
        let missing: Vec<_> = path
            .ancestors()
            .skip(1)
            .take_while(|path| !exists(path))
            .collect();
        missing
            .iter()
            .rev()
            .try_for_each(|path| self.create_dir(path))
    }

    /// Returns whether everything is as it was before.
    fn roll_back(&mut self) -> bool {
        let mut is_complete = true;
        for step in self.steps.drain(..).rev() {
            let result = match &step {
                Step::Renamed { from, to } if !exists(from) => fs::rename(to, from),
                Step::Renamed { .. } => Err(io::ErrorKind::AlreadyExists.into()),
                // Only what was created empty, so this can't remove anything else.
                Step::Created(path) if path.is_dir() => fs::remove_dir(path),
                Step::Created(path) => match path.metadata() {
                    Ok(metadata) if metadata.len() == 0 => fs::remove_file(path),
                    _ => Err(io::ErrorKind::AlreadyExists.into()),
                },
            };
            if let Err(err) = result {
                log::error!("unable to roll back a change to the file tree: {err}");
                is_complete = false;
            }
        }
        is_complete
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    /// Whether the disk is as it was before.
    pub is_undone: bool,
}

impl Failure {
    fn before_start(message: String) -> Self {
        Self {
            message,
            is_undone: true,
        }
    }
}

/// Makes the changes, which have to be valid. If one fails, those before are taken back and
/// nothing is deleted. Returns a warning if all changes were made, but not everything that was
/// deleted could be removed.
pub fn execute(ops: &[Op], root: &Path) -> Result<Option<String>, Failure> {
    let show = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string()
    };

    // A directory in the tree is on the same file system, where renaming is atomic.
    let staging = (0..100)
        .map(|n| root.join(format!(".helix-file-tree-{}-{n}", std::process::id())))
        .find(|path| !exists(path))
        .ok_or("Unable to find a name for a temporary directory".to_string())
        .map_err(Failure::before_start)?;
    fs::create_dir(&staging)
        .map_err(|err| format!("Unable to write to {}: {err}", root.display()))
        .map_err(Failure::before_start)?;
    let mut journal = Journal {
        staging,
        steps: Vec::new(),
    };

    let staged = |staging: &Path, index: usize, op: &Op| {
        let kind = match op {
            Op::Delete { .. } => "delete",
            Op::Move { .. } => "move",
            Op::Copy { .. } => "copy",
            Op::Create { .. } => "create",
        };
        staging.join(format!("{kind}-{index}"))
    };
    let result = (|| -> Result<(), (String, io::Error)> {
        // Copy while everything is still in its place.
        for (index, op) in ops.iter().enumerate() {
            if let Op::Copy { from, .. } = op {
                copy(from, &staged(&journal.staging, index, op))
                    .map_err(|err| (format!("copy {}", show(from)), err))?;
            }
        }

        // Take away what is moved or deleted, starting with what is furthest down.
        let depth = |path: &Path| path.components().count();
        let mut taken: Vec<_> = ops
            .iter()
            .enumerate()
            .filter_map(|(index, op)| match op {
                Op::Delete { path, .. } => Some((index, op, path)),
                Op::Move { from, .. } => Some((index, op, from)),
                _ => None,
            })
            .collect();
        taken.sort_by_key(|(_, _, path)| std::cmp::Reverse(depth(path)));
        for (index, op, path) in taken {
            let to = staged(&journal.staging, index, op);
            let verb = match op {
                Op::Delete { .. } => "delete",
                _ => "move",
            };
            journal
                .rename(path, &to)
                .map_err(|err| (format!("{verb} {}", show(path)), err))?;
        }

        // Put everything into its new place, starting at the top.
        let mut placed: Vec<_> = ops
            .iter()
            .enumerate()
            .filter_map(|(index, op)| Some((index, op, op.target()?)))
            .collect();
        placed.sort_by_key(|(_, _, path)| depth(path));
        for (index, op, path) in placed {
            let from = staged(&journal.staging, index, op);
            journal
                .create_parents(path)
                .and_then(|()| match op {
                    Op::Create { is_dir: true, .. } => journal.create_dir(path),
                    Op::Create { .. } => journal.create_file(path),
                    _ => journal.rename(&from, path),
                })
                .map_err(|err| (format!("write {}", show(path)), err))?;
        }
        Ok(())
    })();

    if let Err((action, err)) = result {
        let is_complete = journal.roll_back();
        // Only copies are left, unless something couldn't be put back.
        if is_complete {
            if let Err(err) = fs::remove_dir_all(&journal.staging) {
                log::error!("unable to remove {}: {err}", journal.staging.display());
            }
            return Err(Failure::before_start(format!(
                "Unable to {action}: {err}. Nothing was changed"
            )));
        }
        return Err(Failure {
            message: format!(
                "Unable to {action}: {err}. Some changes couldn't be taken back, see {}",
                show(&journal.staging)
            ),
            is_undone: false,
        });
    }

    let mut failed = None;
    for (index, op) in ops.iter().enumerate() {
        if let Op::Delete { path, .. } = op {
            if let Err(err) = remove(&staged(&journal.staging, index, op)) {
                failed = Some(format!("{} ({err})", show(path)));
            }
        }
    }
    let removed = fs::remove_dir(&journal.staging);
    Ok(match (failed, removed) {
        (Some(failed), _) => Some(format!(
            "Unable to delete all of {failed}. The rest is in {}",
            show(&journal.staging)
        )),
        (None, Err(err)) => Some(format!(
            "Unable to remove {}: {err}",
            show(&journal.staging)
        )),
        (None, Ok(())) => None,
    })
}

#[cfg(test)]
mod test {
    use super::*;

    struct Dir(tempfile::TempDir);

    impl Dir {
        /// Each file contains its own path.
        fn new(files: &[&str]) -> Self {
            let dir = Self(tempfile::tempdir().unwrap());
            for file in files {
                fs::create_dir_all(dir.path(file).parent().unwrap()).unwrap();
                fs::write(dir.path(file), file).unwrap();
            }
            dir
        }

        fn path(&self, path: &str) -> PathBuf {
            self.0.path().join(path)
        }

        fn op(&self, op: &str) -> Op {
            let mut words = op.split(' ');
            let verb = words.next().unwrap();
            let first = words.next().unwrap();
            let is_dir = first.ends_with('/');
            let path = self.path(first.trim_end_matches('/'));
            let to = words.next().map(|to| self.path(to));
            match (verb, to) {
                ("delete", None) => Op::Delete { path, is_dir },
                ("create", None) => Op::Create { path, is_dir },
                ("move", Some(to)) => Op::Move {
                    from: path,
                    to,
                    is_dir,
                },
                ("copy", Some(to)) => Op::Copy {
                    from: path,
                    to,
                    is_dir,
                },
                _ => panic!("{op}"),
            }
        }

        fn validate(&self, ops: &[&str]) -> Result<(), String> {
            let ops: Vec<_> = ops.iter().map(|op| self.op(op)).collect();
            validate(&ops, self.0.path())
        }

        fn execute(&self, ops: &[&str]) -> Result<Option<String>, String> {
            self.validate(ops)?;
            let ops: Vec<_> = ops.iter().map(|op| self.op(op)).collect();
            execute(&ops, self.0.path()).map_err(|failure| failure.message)
        }

        /// Every path, with the content of the files.
        fn tree(&self) -> Vec<String> {
            fn visit(dir: &Path, root: &Path, all: &mut Vec<String>) {
                for entry in fs::read_dir(dir).unwrap() {
                    let path = entry.unwrap().path();
                    let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                    if path.is_symlink() {
                        all.push(format!("{name}@"));
                    } else if path.is_dir() {
                        all.push(format!("{name}/"));
                        visit(&path, root, all);
                    } else {
                        all.push(format!("{name}={}", fs::read_to_string(&path).unwrap()));
                    }
                }
            }
            let mut all = Vec::new();
            visit(self.0.path(), self.0.path(), &mut all);
            all.sort();
            all
        }
    }

    #[test]
    fn all_kinds() {
        let dir = Dir::new(&["a/one", "a/two", "x", "y"]);
        let ops = [
            "delete x",
            "move y a/why",
            "copy a/ b",
            "create new/deep/file",
            "create empty/",
        ];
        assert_eq!(dir.execute(&ops), Ok(None));
        assert_eq!(
            dir.tree(),
            [
                "a/",
                "a/one=a/one",
                "a/two=a/two",
                "a/why=y",
                "b/",
                "b/one=a/one",
                "b/two=a/two",
                "empty/",
                "new/",
                "new/deep/",
                "new/deep/file=",
            ]
        );
    }

    #[test]
    fn swaps_and_chains() {
        let dir = Dir::new(&["x", "y", "z", "a/f", "b/g"]);
        let ops = ["move x y", "move y z", "move z x", "move a/ b", "move b/ a"];
        assert_eq!(dir.execute(&ops), Ok(None));
        assert_eq!(
            dir.tree(),
            ["a/", "a/g=b/g", "b/", "b/f=a/f", "x=z", "y=x", "z=y"]
        );
    }

    #[test]
    fn nested() {
        // a directory changes places with the one that it's in
        let dir = Dir::new(&["a/b/f", "a/g"]);
        assert_eq!(dir.execute(&["move a/b/ b", "move a/ b/a"]), Ok(None));
        assert_eq!(dir.tree(), ["b/", "b/a/", "b/a/g=a/g", "b/f=a/b/f"]);

        // a file is kept from a deleted directory, and one is replaced in a renamed one
        let dir = Dir::new(&["a/f", "a/g", "b/f", "b/g"]);
        let ops = ["delete a/", "move a/f b2/g", "delete b/g", "move b/ b2"];
        assert_eq!(dir.execute(&ops), Ok(None));
        assert_eq!(dir.tree(), ["b2/", "b2/f=b/f", "b2/g=a/f"]);

        // a file turns into a directory of the same name
        let dir = Dir::new(&["a"]);
        assert_eq!(dir.execute(&["move a a/b"]), Ok(None));
        assert_eq!(dir.tree(), ["a/", "a/b=a"]);
    }

    #[test]
    fn conflicts() {
        let dir = Dir::new(&["a/f", "b/f", "x", "y"]);
        let before = dir.tree();
        for (ops, error) in [
            (&["move x y"][..], "y already exists"),
            (&["copy x y"], "y already exists"),
            (&["create x"], "x already exists"),
            // entries that aren't listed, in a directory that is renamed or copied
            (&["move x a/f"], "a/f already exists"),
            (&["move a/ c", "move x c/f"], "c/f already exists"),
            (&["copy a/ c", "move x c/f"], "c/f already exists"),
            (
                &["copy a/ c", "delete a/f", "move x c/f"],
                "c/f already exists",
            ),
            (&["move x y/z"], "y isn't a directory"),
            (&["create z", "move x z/f"], "z isn't a directory"),
            (&["move a/ a/c"], "a can't be put into itself"),
            (&["copy a/ a/c"], "a can't be put into itself"),
            (&["move gone z"], "gone doesn't exist anymore"),
            (&["delete x/"], "x changed on the disk"),
            (&["delete a"], "a changed on the disk"),
        ] {
            assert_eq!(dir.execute(ops), Err(error.to_string()), "{ops:?}");
        }
        assert_eq!(dir.tree(), before);
    }

    #[test]
    fn rolls_back() {
        let dir = Dir::new(&["a/f", "b/f", "x", "y", "z"]);
        let before = dir.tree();
        let ops = [
            "delete x",
            "delete a/",
            "move y b/y",
            "copy b/ c",
            "create n/m",
            "move z w",
        ];
        let mut ops: Vec<_> = ops.iter().map(|op| dir.op(op)).collect();
        // fails at the end, when everything else is done
        ops.push(Op::Create {
            path: dir.path("n/o/").join("q".repeat(300)),
            is_dir: false,
        });
        let error = execute(&ops, dir.0.path()).unwrap_err().message;
        assert!(error.ends_with("Nothing was changed"), "{error}");
        assert_eq!(dir.tree(), before);

        // something appeared after the changes were checked
        let error = execute(&[dir.op("delete x"), dir.op("move y z")], dir.0.path())
            .unwrap_err()
            .message;
        assert!(error.ends_with("Nothing was changed"), "{error}");
        assert_eq!(dir.tree(), before);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks() {
        use std::os::unix::fs::symlink;
        let outside = Dir::new(&["keep", "sub/keep"]);
        let dir = Dir::new(&["a/f"]);
        symlink(outside.0.path(), dir.path("link")).unwrap();
        symlink(outside.0.path(), dir.path("a/link")).unwrap();
        symlink("nowhere", dir.path("broken")).unwrap();

        // what is behind a link belongs to another place
        for ops in [
            ["delete link/keep"],
            ["move a/f link/f"],
            ["create link/new"],
        ] {
            let error = dir.execute(&ops).unwrap_err();
            assert!(error.contains("outside of the file tree"), "{error}");
        }
        // the link itself can be changed
        let ops = ["copy link/ a/copy", "move broken moved", "delete link/"];
        assert_eq!(dir.execute(&ops), Ok(None));
        assert_eq!(
            dir.tree(),
            ["a/", "a/copy@", "a/f=a/f", "a/link@", "moved@"]
        );
        assert_eq!(dir.execute(&["delete a/"]), Ok(None));
        assert_eq!(dir.tree(), ["moved@"]);
        assert_eq!(outside.tree(), ["keep=keep", "sub/", "sub/keep=sub/keep"]);
    }
}
