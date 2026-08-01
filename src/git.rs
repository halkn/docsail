use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeStage {
    Staged,
    Unstaged,
    Conflicted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: PathBuf,
    pub stage: ChangeStage,
    pub kind: ChangeKind,
}

/// Porcelain status of one path, split into the index and worktree columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeSign {
    pub index: Option<ChangeKind>,
    pub worktree: Option<ChangeKind>,
}

impl TreeSign {
    fn both(kind: ChangeKind) -> Self {
        Self {
            index: Some(kind),
            worktree: Some(kind),
        }
    }
}

pub fn tree_signs(repository_root: &Path, entries: &[StatusEntry]) -> HashMap<PathBuf, TreeSign> {
    let mut signs = HashMap::<PathBuf, TreeSign>::new();

    for entry in entries {
        let sign = signs.entry(repository_root.join(&entry.path)).or_default();
        match entry.stage {
            ChangeStage::Staged => sign.index = Some(entry.kind),
            ChangeStage::Unstaged if entry.kind == ChangeKind::Untracked => {
                *sign = TreeSign::both(ChangeKind::Untracked);
            }
            ChangeStage::Unstaged => sign.worktree = Some(entry.kind),
            ChangeStage::Conflicted => *sign = TreeSign::both(ChangeKind::Conflicted),
        }
    }

    signs
}

#[derive(Debug)]
pub struct GitError(String);

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

pub fn repository_root(path: &Path) -> Result<Option<PathBuf>, GitError> {
    let output = Command::new("git")
        .current_dir(path)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|error| GitError(format!("could not run git: {error}")))?;
    if !output.status.success() {
        return Ok(None);
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((!root.is_empty()).then(|| PathBuf::from(root)))
}

pub fn status(repository_root: &Path) -> Result<Vec<StatusEntry>, GitError> {
    let output = Command::new("git")
        .current_dir(repository_root)
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=all"])
        .output()
        .map_err(|error| GitError(format!("could not run git status: {error}")))?;
    if !output.status.success() {
        return Err(GitError(format!(
            "git status failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    parse_status(&output.stdout)
}

pub fn run_hunk_pager(repository_root: &Path, path: &Path) -> Result<(), GitError> {
    let mut git = Command::new("git")
        .current_dir(repository_root)
        .args(["diff", "HEAD", "--"])
        .arg(path)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| GitError(format!("could not run git diff: {error}")))?;
    let diff = git
        .stdout
        .take()
        .ok_or_else(|| GitError("could not read git diff output".to_owned()))?;
    let status = Command::new("hunk")
        .current_dir(repository_root)
        .args(["pager", "--pager"])
        .stdin(Stdio::from(diff))
        .status()
        .map_err(|error| GitError(format!("could not start hunk: {error}")))?;
    let git_status = git
        .wait()
        .map_err(|error| GitError(format!("could not wait for git diff: {error}")))?;
    if !git_status.success() {
        return Err(GitError(format!("git diff exited with {git_status}")));
    }
    if !status.success() {
        Err(GitError(format!("hunk exited with {status}")))
    } else {
        Ok(())
    }
}

fn parse_status(output: &[u8]) -> Result<Vec<StatusEntry>, GitError> {
    let mut records = output.split(|byte| *byte == 0);
    let mut entries = Vec::new();
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        if record.len() < 3 || record[2] != b' ' {
            return Err(GitError("could not parse git status output".to_owned()));
        }
        let index = record[0];
        let worktree = record[1];
        let path = PathBuf::from(String::from_utf8_lossy(&record[3..]).into_owned());
        if matches!(index, b'R' | b'C') || matches!(worktree, b'R' | b'C') {
            records
                .next()
                .ok_or_else(|| GitError("could not parse renamed path".to_owned()))?;
        }
        if index == b'!' && worktree == b'!' {
            continue;
        }
        if index == b'?' && worktree == b'?' {
            entries.push(StatusEntry {
                path,
                stage: ChangeStage::Unstaged,
                kind: ChangeKind::Untracked,
            });
            continue;
        }
        if index == b'U' || worktree == b'U' {
            entries.push(StatusEntry {
                path,
                stage: ChangeStage::Conflicted,
                kind: ChangeKind::Conflicted,
            });
            continue;
        }
        if index != b' ' {
            entries.push(StatusEntry {
                path: path.clone(),
                stage: ChangeStage::Staged,
                kind: change_kind(index)?,
            });
        }
        if worktree != b' ' {
            entries.push(StatusEntry {
                path,
                stage: ChangeStage::Unstaged,
                kind: change_kind(worktree)?,
            });
        }
    }
    Ok(entries)
}

fn change_kind(status: u8) -> Result<ChangeKind, GitError> {
    match status {
        b'A' => Ok(ChangeKind::Added),
        b'M' => Ok(ChangeKind::Modified),
        b'D' => Ok(ChangeKind::Deleted),
        b'R' => Ok(ChangeKind::Renamed),
        b'C' => Ok(ChangeKind::Copied),
        b'T' => Ok(ChangeKind::TypeChanged),
        b'?' => Ok(ChangeKind::Untracked),
        b'U' => Ok(ChangeKind::Conflicted),
        _ => Err(GitError("could not parse git status code".to_owned())),
    }
}

pub fn change_symbol(kind: ChangeKind) -> char {
    match kind {
        ChangeKind::Added => 'A',
        ChangeKind::Modified => 'M',
        ChangeKind::Deleted => 'D',
        ChangeKind::Renamed => 'R',
        ChangeKind::Copied => 'C',
        ChangeKind::TypeChanged => 'T',
        ChangeKind::Untracked => '?',
        ChangeKind::Conflicted => 'U',
    }
}

#[cfg(test)]
mod tests {
    use super::{ChangeKind, ChangeStage, StatusEntry, TreeSign, parse_status, tree_signs};
    use std::path::{Path, PathBuf};

    #[test]
    fn parses_staged_and_unstaged_changes_separately() {
        let entries = parse_status(b"MM guide.md\0?? new file.md\0").unwrap();

        assert_eq!(
            entries,
            vec![
                super::StatusEntry {
                    path: PathBuf::from("guide.md"),
                    stage: ChangeStage::Staged,
                    kind: ChangeKind::Modified,
                },
                super::StatusEntry {
                    path: PathBuf::from("guide.md"),
                    stage: ChangeStage::Unstaged,
                    kind: ChangeKind::Modified,
                },
                super::StatusEntry {
                    path: PathBuf::from("new file.md"),
                    stage: ChangeStage::Unstaged,
                    kind: ChangeKind::Untracked,
                },
            ]
        );
    }

    #[test]
    fn parses_renamed_paths_without_treating_the_old_path_as_a_record() {
        let entries = parse_status(b"R  new.md\0old.md\0").unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, PathBuf::from("new.md"));
        assert_eq!(entries[0].kind, ChangeKind::Renamed);
    }

    #[test]
    fn parses_conflicts_once() {
        let entries = parse_status(b"UU conflicted.md\0").unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].stage, ChangeStage::Conflicted);
        assert_eq!(entries[0].kind, ChangeKind::Conflicted);
    }

    #[test]
    fn combines_staged_and_unstaged_statuses_into_porcelain_signs() {
        let entries = vec![
            StatusEntry {
                path: PathBuf::from("guide.md"),
                stage: ChangeStage::Staged,
                kind: ChangeKind::Added,
            },
            StatusEntry {
                path: PathBuf::from("guide.md"),
                stage: ChangeStage::Unstaged,
                kind: ChangeKind::Modified,
            },
            StatusEntry {
                path: PathBuf::from("new.md"),
                stage: ChangeStage::Unstaged,
                kind: ChangeKind::Untracked,
            },
            StatusEntry {
                path: PathBuf::from("both.md"),
                stage: ChangeStage::Conflicted,
                kind: ChangeKind::Conflicted,
            },
        ];

        let signs = tree_signs(Path::new("workspace"), &entries);

        assert_eq!(
            signs.get(Path::new("workspace/guide.md")),
            Some(&TreeSign {
                index: Some(ChangeKind::Added),
                worktree: Some(ChangeKind::Modified),
            })
        );
        assert_eq!(
            signs.get(Path::new("workspace/new.md")),
            Some(&TreeSign::both(ChangeKind::Untracked))
        );
        assert_eq!(
            signs.get(Path::new("workspace/both.md")),
            Some(&TreeSign::both(ChangeKind::Conflicted))
        );
    }
}
