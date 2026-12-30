use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub(crate) struct StagedFile {
    pub path: String,
    pub before: String,
    pub after: String,
}

pub(crate) struct StageRequest<'a> {
    pub stage_id: &'a str,
    pub base_revision: &'a str,
    pub candidate_revision: &'a str,
    pub protected_changes: &'a [String],
    pub files: &'a [StagedFile],
}

pub(crate) fn create_stage(root: &Path, request: StageRequest<'_>) -> Result<(), String> {
    validate_stage_id(request.stage_id)?;
    let directory = stage_directory(root, request.stage_id);
    ensure_stages_directory(root)?;
    fs::create_dir(&directory).map_err(|error| error.to_string())?;
    let manifest = serde_json::json!({
        "schema": 1,
        "stage_id": request.stage_id,
        "base_revision": request.base_revision,
        "candidate_revision": request.candidate_revision,
        "protected_changes": request.protected_changes,
        "files": request.files.iter().map(|file| serde_json::json!({
            "path": file.path,
            "before": file.before,
            "after": file.after
        })).collect::<Vec<_>>()
    });
    fs::write(directory.join("manifest.json"), manifest.to_string())
        .map_err(|error| error.to_string())
}

pub(crate) fn publish(
    root: &Path,
    stage_id: &str,
    current_revision: &str,
    allow_protected: bool,
    interrupt_after: Option<usize>,
) -> Result<(), String> {
    validate_stage_id(stage_id)?;
    let journal_path = publication_record(root);
    if journal_path.exists() {
        return Err("publication recovery is pending; run `al patch --recover` first".into());
    }
    let stage = read_stage(root, stage_id)?;
    ensure_base_revision(&stage, current_revision)?;
    ensure_protected_permission(&stage, allow_protected)?;
    verify_before_images(root, &stage)?;
    write_json_atomically(
        &journal_path,
        &serde_json::json!({"schema":1,"stage_id":stage_id}),
    )?;
    apply_stage(root, stage_id, &stage, interrupt_after)?;
    fs::remove_file(journal_path).map_err(|error| error.to_string())
}

pub(crate) fn recover(root: &Path, interrupt_after: Option<usize>) -> Result<(), String> {
    ensure_agentlang_directory(root)?;
    let journal_path = publication_record(root);
    let journal: serde_json::Value = read_json(&journal_path)?;
    let stage_id = required_string(&journal, "stage_id")?;
    validate_stage_id(stage_id)?;
    let stage = read_stage(root, stage_id)?;
    apply_stage(root, stage_id, &stage, interrupt_after)?;
    fs::remove_file(journal_path).map_err(|error| error.to_string())
}

pub(crate) fn staged_candidate(
    root: &Path,
    stage_id: &str,
) -> Result<(String, Vec<StagedFile>), String> {
    validate_stage_id(stage_id)?;
    let stage = read_stage(root, stage_id)?;
    Ok((
        required_string(&stage, "candidate_revision")?.to_owned(),
        staged_files(&stage)?,
    ))
}

fn apply_stage(
    root: &Path,
    stage_id: &str,
    stage: &serde_json::Value,
    interrupt_after: Option<usize>,
) -> Result<(), String> {
    let files = staged_files(stage)?;
    for (index, file) in files.iter().enumerate() {
        apply_file(root, stage_id, index, file)?;
        if interrupt_after == Some(index + 1) {
            return Err(format!(
                "simulated publication interruption after {} file(s)",
                index + 1
            ));
        }
    }
    Ok(())
}

fn apply_file(root: &Path, stage_id: &str, index: usize, file: &StagedFile) -> Result<(), String> {
    let target = safe_target(root, &file.path)?;
    let current = fs::read_to_string(&target).map_err(|error| error.to_string())?;
    if current == file.after {
        return Ok(());
    }
    if current != file.before {
        return Err(format!("publication conflict at {}", file.path));
    }
    replace_atomically(&target, stage_id, index, &file.after)
}

fn replace_atomically(
    target: &Path,
    stage_id: &str,
    index: usize,
    content: &str,
) -> Result<(), String> {
    let parent = target.parent().ok_or("target has no parent")?;
    let permissions = fs::metadata(target)
        .map_err(|error| error.to_string())?
        .permissions();
    let temporary = create_temporary_file(parent, stage_id, index, content)?;
    fs::set_permissions(&temporary, permissions).map_err(|error| error.to_string())?;
    fs::rename(temporary, target).map_err(|error| error.to_string())
}

fn create_temporary_file(
    parent: &Path,
    stage_id: &str,
    index: usize,
    content: &str,
) -> Result<PathBuf, String> {
    for attempt in 0..1000 {
        let path = parent.join(format!(".agentlang-{stage_id}-{index}-{attempt}.tmp"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(content.as_bytes())
                    .map_err(|error| error.to_string())?;
                file.sync_all().map_err(|error| error.to_string())?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("could not allocate a unique publication temporary file".into())
}

fn write_json_atomically(path: &Path, value: &serde_json::Value) -> Result<(), String> {
    ensure_agentlang_directory(
        path.parent()
            .and_then(Path::parent)
            .ok_or("journal has no project root")?,
    )?;
    let parent = path.parent().ok_or("journal has no parent")?;
    let temp = create_temporary_file(parent, "journal", 0, &value.to_string())?;
    fs::hard_link(&temp, path).map_err(|error| error.to_string())?;
    fs::remove_file(temp).map_err(|error| error.to_string())
}

fn ensure_stages_directory(root: &Path) -> Result<(), String> {
    ensure_agentlang_directory(root)?;
    ensure_plain_directory(&root.join(".agentlang/stages"))
}

fn ensure_agentlang_directory(root: &Path) -> Result<(), String> {
    ensure_plain_directory(&root.join(".agentlang"))
}

fn ensure_plain_directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => Ok(()),
        Ok(_) => Err(format!("{} is not a regular directory", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(path).map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn ensure_base_revision(stage: &serde_json::Value, current_revision: &str) -> Result<(), String> {
    let base = required_string(stage, "base_revision")?;
    if base == current_revision {
        Ok(())
    } else {
        Err(format!(
            "stale staged base: expected {base}, loaded {current_revision}"
        ))
    }
}

fn ensure_protected_permission(stage: &serde_json::Value, allowed: bool) -> Result<(), String> {
    let protected = stage
        .get("protected_changes")
        .and_then(serde_json::Value::as_array)
        .ok_or("stage manifest has invalid protected_changes")?;
    if protected.is_empty() || allowed {
        return Ok(());
    }
    Err(format!(
        "protected changes require --allow-protected: {protected:?}"
    ))
}

fn verify_before_images(root: &Path, stage: &serde_json::Value) -> Result<(), String> {
    for file in staged_files(stage)? {
        let target = safe_target(root, &file.path)?;
        let current = fs::read_to_string(&target).map_err(|error| error.to_string())?;
        if current != file.before {
            return Err(format!("stale staged base: file {} changed", file.path));
        }
    }
    Ok(())
}

fn staged_files(stage: &serde_json::Value) -> Result<Vec<StagedFile>, String> {
    stage
        .get("files")
        .and_then(serde_json::Value::as_array)
        .ok_or("stage manifest has invalid files")?
        .iter()
        .map(|item| {
            Ok(StagedFile {
                path: required_string(item, "path")?.to_owned(),
                before: required_string(item, "before")?.to_owned(),
                after: required_string(item, "after")?.to_owned(),
            })
        })
        .collect()
}

fn safe_target(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    if path
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!("unsafe staged path {relative:?}"));
    }
    let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
    let target = canonical_root.join(path);
    let metadata = fs::symlink_metadata(&target).map_err(|error| error.to_string())?;
    if !metadata.file_type().is_file() {
        return Err(format!(
            "staged target {} is not a regular file",
            target.display()
        ));
    }
    let canonical_target = target.canonicalize().map_err(|error| error.to_string())?;
    if !canonical_target.starts_with(canonical_root) {
        return Err(format!(
            "staged target {} escapes its project",
            target.display()
        ));
    }
    Ok(canonical_target)
}

fn read_stage(root: &Path, stage_id: &str) -> Result<serde_json::Value, String> {
    ensure_stages_directory(root)?;
    let directory = stage_directory(root, stage_id);
    let metadata = fs::symlink_metadata(&directory).map_err(|error| error.to_string())?;
    if !metadata.file_type().is_dir() {
        return Err("stage path is not a regular directory".into());
    }
    let parent = root
        .join(".agentlang/stages")
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !directory
        .canonicalize()
        .map_err(|error| error.to_string())?
        .starts_with(parent)
    {
        return Err("stage path escapes the project".into());
    }
    let path = directory.join("manifest.json");
    let stage = read_json(&path)?;
    if required_string(&stage, "stage_id")? != stage_id {
        return Err("stage identifier does not match its manifest".into());
    }
    Ok(stage)
}

fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.file_type().is_file() {
        return Err(format!("{} is not a regular metadata file", path.display()));
    }
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

fn required_string<'a>(value: &'a serde_json::Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("stage manifest has invalid {key}"))
}

fn stage_directory(root: &Path, stage_id: &str) -> PathBuf {
    root.join(".agentlang").join("stages").join(stage_id)
}

fn publication_record(root: &Path) -> PathBuf {
    root.join(".agentlang").join("publication.json")
}

fn validate_stage_id(stage_id: &str) -> Result<(), String> {
    if stage_id.is_empty()
        || !stage_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err("stage identifier contains unsupported characters".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{StageRequest, StagedFile, create_stage, publish, recover};

    #[test]
    fn protected_changes_require_permission_before_publication() {
        let project = tempfile::tempdir().unwrap();
        let source = project.path().join("module.al");
        std::fs::write(&source, "old").unwrap();
        create_stage(
            project.path(),
            StageRequest {
                stage_id: "patch-protected",
                base_revision: "base-rev",
                candidate_revision: "candidate-rev",
                protected_changes: &[],
                files: &[StagedFile {
                    path: "module.al".into(),
                    before: "old".into(),
                    after: "new".into(),
                }],
            },
        )
        .unwrap();
        let manifest_path = project
            .path()
            .join(".agentlang/stages/patch-protected/manifest.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        manifest["protected_changes"] = serde_json::json!(["contracts"]);
        std::fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();

        let denied = publish(project.path(), "patch-protected", "base-rev", false, None);

        assert!(denied.unwrap_err().contains("--allow-protected"));
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "old");
        publish(project.path(), "patch-protected", "base-rev", true, None).unwrap();
        assert_eq!(std::fs::read_to_string(source).unwrap(), "new");
    }

    #[test]
    fn staged_path_traversal_is_rejected_before_publication() {
        let container = tempfile::tempdir().unwrap();
        let root = container.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let outside = container.path().join("outside.al");
        std::fs::write(&outside, "outside source").unwrap();
        create_stage(
            &root,
            StageRequest {
                stage_id: "patch-escape",
                base_revision: "base-rev",
                candidate_revision: "candidate-rev",
                protected_changes: &[],
                files: &[StagedFile {
                    path: "../outside.al".into(),
                    before: "outside source".into(),
                    after: "modified source".into(),
                }],
            },
        )
        .unwrap();

        let denied = publish(&root, "patch-escape", "base-rev", false, None);

        assert!(denied.unwrap_err().contains("unsafe staged path"));
        assert_eq!(std::fs::read_to_string(outside).unwrap(), "outside source");
        assert!(!root.join(".agentlang/publication.json").exists());
    }

    #[test]
    fn interrupted_multi_file_publication_recovers_one_consistent_revision() {
        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir(project.path().join("src")).unwrap();
        let first = project.path().join("src/first.al");
        let second = project.path().join("src/second.al");
        std::fs::write(&first, "old first").unwrap();
        std::fs::write(&second, "old second").unwrap();
        create_stage(
            project.path(),
            StageRequest {
                stage_id: "patch-test",
                base_revision: "base-rev",
                candidate_revision: "candidate-rev",
                protected_changes: &[],
                files: &[
                    StagedFile {
                        path: "src/first.al".into(),
                        before: "old first".into(),
                        after: "new first".into(),
                    },
                    StagedFile {
                        path: "src/second.al".into(),
                        before: "old second".into(),
                        after: "new second".into(),
                    },
                ],
            },
        )
        .unwrap();

        let interrupted = publish(project.path(), "patch-test", "base-rev", false, Some(1));

        assert!(
            interrupted
                .unwrap_err()
                .contains("simulated publication interruption")
        );
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "new first");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "old second");
        recover(project.path(), None).unwrap();
        assert_eq!(std::fs::read_to_string(first).unwrap(), "new first");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "new second");
        assert!(!project.path().join(".agentlang/publication.json").exists());
    }
}
