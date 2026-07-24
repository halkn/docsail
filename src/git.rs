use std::{
    fmt,
    path::{Path, PathBuf},
    process::Command,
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

impl StatusEntry {
    pub fn label(&self) -> String {
        let stage = match self.stage {
            ChangeStage::Staged => "staged",
            ChangeStage::Unstaged => "unstaged",
            ChangeStage::Conflicted => "conflicted",
        };
        let kind = match self.kind {
            ChangeKind::Added => "added",
            ChangeKind::Modified => "modified",
            ChangeKind::Deleted => "deleted",
            ChangeKind::Renamed => "renamed",
            ChangeKind::Copied => "copied",
            ChangeKind::TypeChanged => "type changed",
            ChangeKind::Untracked => "untracked",
            ChangeKind::Conflicted => "conflicted",
        };
        format!("{stage:10} {kind:12} {}", self.path.display())
    }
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

pub fn run_hunk(repository_root: &Path, entry: &StatusEntry) -> Result<(), GitError> {
    let status = hunk_command(repository_root, entry)
        .status()
        .map_err(|error| GitError(format!("could not start hunk: {error}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(GitError(format!("hunk exited with {status}")))
    }
}

fn hunk_command(repository_root: &Path, entry: &StatusEntry) -> Command {
    let mut command = Command::new("hunk");
    command.current_dir(repository_root).arg("diff");
    if entry.stage == ChangeStage::Staged {
        command.arg("--staged");
    }
    command.arg("--").arg(&entry.path);
    command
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

#[cfg(test)]
mod tests {
    use super::{ChangeKind, ChangeStage, StatusEntry, hunk_command, parse_status};
    use std::path::PathBuf;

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
    fn builds_a_staged_hunk_command_with_a_path_separator() {
        let command = hunk_command(
            PathBuf::from("/repo").as_path(),
            &StatusEntry {
                path: PathBuf::from("-notes.md"),
                stage: ChangeStage::Staged,
                kind: ChangeKind::Modified,
            },
        );

        assert_eq!(command.get_program(), "hunk");
        assert_eq!(
            command
                .get_args()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["diff", "--staged", "--", "-notes.md"]
        );
    }
}
