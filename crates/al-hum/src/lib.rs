use al_core::Project;
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::io;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    #[serde(skip)]
    pub module: String,
    pub target: String,
    pub locale: String,
    pub author: String,
    pub title: String,
    pub why: String,
    pub revision: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar {
    version: u32,
    module: String,
    #[serde(default)]
    note: Vec<Note>,
    #[serde(default, rename = "rename")]
    renames: Vec<AnchorRename>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchorRename {
    from: String,
    to: String,
}

#[derive(Debug)]
pub enum NoteError {
    Io(io::Error),
    Invalid(String),
}

impl std::fmt::Display for NoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoteError::Io(error) => write!(f, "note I/O: {error}"),
            NoteError::Invalid(reason) => write!(f, "invalid note: {reason}"),
        }
    }
}

impl std::error::Error for NoteError {}

pub fn load_notes(project: &Project) -> Result<Vec<Note>, NoteError> {
    let mut notes = Vec::new();
    for module in project.modules.values() {
        let path = module.path.with_extension("hum");
        let Some(sidecar) = read_sidecar(&path, &module.name)? else {
            continue;
        };
        let mut module_notes = sidecar.note;
        apply_anchor_renames(&mut module_notes, &sidecar.renames, &path)?;
        notes.extend(module_notes.into_iter().map(|mut note| {
            note.module.clone_from(&module.name);
            note
        }));
    }
    Ok(notes)
}

fn read_sidecar(path: &std::path::Path, module_name: &str) -> Result<Option<Sidecar>, NoteError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(NoteError::Io(error)),
    };
    let sidecar: Sidecar = toml::from_str(&text)
        .map_err(|error| NoteError::Invalid(format!("{}: {error}", path.display())))?;
    if sidecar.version != 1 || sidecar.module != module_name {
        return Err(NoteError::Invalid(format!(
            "{}: version or module does not match the neighboring .al file",
            path.display()
        )));
    }
    Ok(Some(sidecar))
}

fn apply_anchor_renames(
    notes: &mut [Note],
    renames: &[AnchorRename],
    path: &std::path::Path,
) -> Result<(), NoteError> {
    validate_anchor_renames(renames, path)?;
    for note in notes {
        if let Some(rename) = renames.iter().find(|rename| rename.from == note.target) {
            note.target.clone_from(&rename.to);
        }
    }
    Ok(())
}

fn validate_anchor_renames(
    renames: &[AnchorRename],
    path: &std::path::Path,
) -> Result<(), NoteError> {
    let mut sources = HashSet::new();
    for rename in renames {
        validate_anchor_rename(rename, &mut sources, path)?;
    }
    Ok(())
}

fn validate_anchor_rename(
    rename: &AnchorRename,
    sources: &mut HashSet<String>,
    path: &std::path::Path,
) -> Result<(), NoteError> {
    if rename.from.is_empty() || rename.to.is_empty() || rename.from == rename.to {
        return Err(NoteError::Invalid(format!(
            "{}: invalid anchor rename",
            path.display()
        )));
    }
    if !sources.insert(rename.from.clone()) {
        return Err(NoteError::Invalid(format!(
            "{}: duplicate anchor rename source {}",
            path.display(),
            rename.from
        )));
    }
    Ok(())
}

pub fn validate_notes(project: &Project, notes: &[Note]) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    for note in notes {
        validate_note(project, note, &mut seen, &mut warnings);
    }
    warnings
}

fn validate_note(
    project: &Project,
    note: &Note,
    seen: &mut HashSet<(String, String, String)>,
    warnings: &mut Vec<String>,
) {
    report_duplicate_note(note, seen, warnings);
    report_note_control_characters(note, warnings);
    if !note_target_exists(project, note) {
        warnings.push(format!("orphan note {}:{}", note.module, note.target));
    }
    report_note_revision(project, note, warnings);
}

fn report_duplicate_note(
    note: &Note,
    seen: &mut HashSet<(String, String, String)>,
    warnings: &mut Vec<String>,
) {
    let address = (
        note.module.clone(),
        note.target.clone(),
        note.locale.clone(),
    );
    if !seen.insert(address) {
        warnings.push(format!(
            "duplicate note {}:{} ({})",
            note.module, note.target, note.locale
        ));
    }
}

fn report_note_control_characters(note: &Note, warnings: &mut Vec<String>) {
    let metadata_fields = [
        note.target.as_str(),
        note.locale.as_str(),
        note.author.as_str(),
    ];
    let prose_fields = [note.title.as_str(), note.why.as_str()];
    let metadata_has_control = metadata_fields
        .iter()
        .any(|field| field.chars().any(char::is_control));
    let prose_has_disallowed_control = prose_fields
        .iter()
        .any(|field| contains_disallowed_text_control(field));
    if metadata_has_control || prose_has_disallowed_control {
        warnings.push(format!(
            "control character in note {}:{}",
            note.module, note.target
        ));
    }
}

fn note_target_exists(project: &Project, note: &Note) -> bool {
    project.modules.get(&note.module).is_some_and(|module| {
        if note.target == "module" {
            true
        } else if let Some((function, node)) = note.target.split_once("/@") {
            module.bodies.iter().any(|body| {
                body.function == function && body.nodes.iter().any(|entry| entry.id == node)
            })
        } else {
            module
                .functions
                .iter()
                .chain(&module.external)
                .any(|signature| signature.name == note.target)
        }
    })
}

fn report_note_revision(project: &Project, note: &Note, warnings: &mut Vec<String>) {
    match note.revision.as_deref() {
        Some(revision)
            if al_core::project_semantic_revision(project, &note.module).as_deref()
                == Some(revision) => {}
        Some(_) => warnings.push(format!("stale revision {}:{}", note.module, note.target)),
        None => warnings.push(format!("unverified note {}:{}", note.module, note.target)),
    }
}

fn contains_disallowed_text_control(text: &str) -> bool {
    text.chars().any(|character| {
        character.is_control() && character != char::from(10) && character != char::from(9)
    })
}
