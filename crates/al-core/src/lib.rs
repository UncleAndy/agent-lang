use pest::Parser;
use pest_derive::Parser as DeriveParser;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

mod render;
mod snapshot;
pub use render::render_module;
pub use snapshot::*;

#[cfg(debug_assertions)]
const _GRAMMAR: &str = include_str!("text.pest");

#[derive(DeriveParser)]
#[grammar = "text.pest"]
struct Grammar;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceSpan {
    pub byte_start: usize,
    pub byte_end: usize,
    pub line_start: usize,
    pub column_start: usize,
    pub line_end: usize,
    pub column_end: usize,
}

impl SourceSpan {
    fn from_pest(span: pest::Span<'_>) -> Self {
        let (line_start, column_start) = span.start_pos().line_col();
        let (line_end, column_end) = span.end_pos().line_col();
        Self {
            byte_start: span.start(),
            byte_end: span.end(),
            line_start,
            column_start,
            line_end,
            column_end,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExternalStability {
    Stable,
    Variable,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExternalReplay {
    Once,
    Idempotent,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExternalBehavior {
    pub stability: ExternalStability,
    pub replay: ExternalReplay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub args: Vec<String>,
    pub arg_types: Vec<String>,
    pub returns: String,
    pub pure: bool,
    pub effects: Vec<String>,
    pub behavior: Option<ExternalBehavior>,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContractKind {
    Requires,
    Ensures,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractClause {
    pub owner: String,
    pub kind: ContractKind,
    pub expression: String,
    pub source_span: SourceSpan,
    pub value_references: Vec<String>,
    pub symbol_references: Vec<SymbolReference>,
}

#[derive(Debug, Clone)]
pub struct Module {
    pub language: String,
    pub name: String,
    pub path: PathBuf,
    pub source_span: SourceSpan,
    pub source_text: String,
    pub functions: Vec<Signature>,
    pub external: Vec<Signature>,
    pub declared_types: Vec<String>,
    pub type_spans: BTreeMap<String, SourceSpan>,
    pub records: BTreeMap<String, Vec<(String, String)>>,
    pub enums: BTreeMap<String, BTreeSet<String>>,
    pub opaque_types: BTreeSet<String>,
    pub references: Vec<SymbolReference>,
    pub bodies: Vec<FunctionBody>,
    pub contracts: Vec<ContractClause>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionBody {
    pub function: String,
    pub domain: Option<ExecutionDomain>,
    pub line: usize,
    pub source_span: SourceSpan,
    pub return_type: String,
    pub return_source_span: SourceSpan,
    pub parameters: Vec<String>,
    pub parameter_types: Vec<String>,
    pub nodes: Vec<GraphNode>,
    pub return_references: Vec<String>,
    pub return_expression: String,
    pub return_call: Option<GraphNode>,
    pub return_calls: Vec<GraphNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphNode {
    pub id: String,
    pub result_type: String,
    pub callee: String,
    pub scalar_transfer: bool,
    pub argument_count: usize,
    pub argument_values: Vec<String>,
    pub argument_calls: Vec<Option<GraphNode>>,
    pub nested_calls: Vec<GraphNode>,
    pub arguments: Vec<String>,
    pub callbacks: Vec<String>,
    pub after: Vec<String>,
    pub line: usize,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
}

fn canonical_expression_pair(pair: pest::iterators::Pair<Rule>) -> String {
    let rule = pair.as_rule();
    if rule != Rule::expr {
        return format!("{rule:?}({})", pair.as_str().trim());
    }
    let mut children = pair.into_inner();
    let Some(first) = children.next() else {
        return "expr()".into();
    };
    if first.as_rule() == Rule::expr {
        let Some(second) = children.next() else {
            return canonical_expression_pair(first);
        };
        let mut parts = vec![
            canonical_expression_pair(first),
            canonical_expression_pair(second),
        ];
        parts.extend(children.map(canonical_expression_pair));
        return format!("expr({})", parts.join(","));
    }
    let mut parts = vec![canonical_expression_pair(first)];
    parts.extend(children.map(canonical_expression_pair));
    format!("expr({})", parts.join(","))
}

fn canonical_expression(expression: &str) -> String {
    Grammar::parse(Rule::expr, expression)
        .ok()
        .and_then(|mut pairs| pairs.next())
        .map(canonical_expression_pair)
        .unwrap_or_else(|| expression.trim().to_owned())
}

fn fnv1a64_revision(canonical: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in canonical.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("fnv1a64:{hash:016x}")
}

pub fn semantic_revision(module: &Module) -> String {
    let mut canonical = String::new();
    canonical.push_str(&module.language);
    canonical.push('\n');
    canonical.push_str(&module.name);
    canonical.push('\n');
    for signature in &module.functions {
        canonical.push_str(&format!(
            "fn {}({}) -> {} pure={} effects={:?} arg_types={:?} behavior={:?}\n",
            signature.name,
            signature.args.join(","),
            signature.returns,
            signature.pure,
            signature.effects,
            signature.arg_types,
            signature.behavior
        ));
    }
    for signature in &module.external {
        canonical.push_str(&format!(
            "external {}({}) -> {} pure={} effects={:?} arg_types={:?} behavior={:?}\n",
            signature.name,
            signature.args.join(","),
            signature.returns,
            signature.pure,
            signature.effects,
            signature.arg_types,
            signature.behavior
        ));
    }
    canonical.push_str(&format!(
        "types={:?} records={:?} enums={:?} opaque={:?}\n",
        module.declared_types, module.records, module.enums, module.opaque_types
    ));
    for body in &module.bodies {
        canonical.push_str(&format!(
            "body {} domain={:?} params={:?}/{:?}\n",
            body.function, body.domain, body.parameters, body.parameter_types
        ));
        for node in &body.nodes {
            let argument_values = node
                .argument_values
                .iter()
                .map(|value| canonical_expression(value))
                .collect::<Vec<_>>();
            canonical.push_str(&format!(
                "node {} {} {} arity={} args={:?} vals={:?} callbacks={:?} after={:?}{}\n",
                node.id,
                node.result_type,
                node.callee,
                node.argument_count,
                node.arguments,
                argument_values,
                node.callbacks,
                node.after,
                if node.scalar_transfer {
                    " transfer=scalar"
                } else {
                    ""
                }
            ));
        }
        canonical.push_str(&format!(
            "return {} {:?}\n",
            canonical_expression(&body.return_expression),
            body.return_references
        ));
    }
    for contract in &module.contracts {
        canonical.push_str(&format!(
            "contract {} {:?} {}\n",
            contract.owner,
            contract.kind,
            canonical_expression(&contract.expression)
        ));
    }
    for reference in &module.references {
        canonical.push_str("reference=");
        canonical.push_str(&reference.path);
        canonical.push('\n');
    }
    fnv1a64_revision(&canonical)
}

pub fn project_semantic_revision(project: &Project, module_path: &str) -> Option<String> {
    let module = project.modules.get(module_path)?;
    let mut dependencies = BTreeSet::from([module_path.to_owned()]);
    let mut pending = vec![module_path.to_owned()];
    while let Some(current) = pending.pop() {
        let current_module = project.modules.get(&current)?;
        for reference in &current_module.references {
            if let Some((referenced_module, _)) = reference.path.rsplit_once("::")
                && project.modules.contains_key(referenced_module)
                && dependencies.insert(referenced_module.to_owned())
            {
                pending.push(referenced_module.to_owned());
            }
        }
    }
    if dependencies.len() == 1 {
        return Some(semantic_revision(module));
    }
    let mut canonical = String::new();
    for dependency in dependencies {
        canonical.push_str(&dependency);
        canonical.push('\n');
        canonical.push_str(&semantic_revision(project.modules.get(&dependency)?));
        canonical.push('\n');
    }
    Some(fnv1a64_revision(&canonical))
}

pub fn function_edges(body: &FunctionBody) -> Vec<GraphEdge> {
    let mut edges = BTreeSet::new();
    for node in &body.nodes {
        for reference in &node.arguments {
            edges.insert(GraphEdge {
                from: reference.clone(),
                to: format!("@{}", node.id),
                kind: "data",
            });
        }
        for predecessor in &node.after {
            edges.insert(GraphEdge {
                from: format!("@{predecessor}"),
                to: format!("@{}", node.id),
                kind: "completion",
            });
        }
        edges.insert(GraphEdge {
            from: format!("@{}", node.id),
            to: "return".into(),
            kind: "barrier",
        });
    }
    for reference in &body.return_references {
        edges.insert(GraphEdge {
            from: reference.clone(),
            to: "return".into(),
            kind: "data",
        });
    }
    edges.into_iter().collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolReference {
    pub path: String,
    pub line: usize,
    pub source_span: SourceSpan,
}

#[derive(Debug)]
pub struct Project {
    pub language: String,
    pub modules: BTreeMap<String, Module>,
    pub entry: Option<String>,
    pub resources: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSite {
    pub module: String,
    pub function: String,
    pub node: String,
    pub line: usize,
    pub callback: bool,
}

pub fn callers(project: &Project, target: &str) -> Vec<CallSite> {
    let mut sites = Vec::new();
    for module in project.modules.values() {
        for body in &module.bodies {
            for node in body_call_nodes(body) {
                let targets = std::iter::once((&node.callee, false))
                    .chain(node.callbacks.iter().map(|callback| (callback, true)));
                for (callee, callback) in targets {
                    let qualified = if callee.contains("::") {
                        callee.clone()
                    } else {
                        format!("{}::{callee}", module.name)
                    };
                    if qualified == target {
                        sites.push(CallSite {
                            module: module.name.clone(),
                            function: body.function.clone(),
                            node: if body
                                .nodes
                                .iter()
                                .any(|source_node| source_node.source_span == node.source_span)
                            {
                                node.id.clone()
                            } else {
                                format!("{}@{}", node.id, node.source_span.byte_start)
                            },
                            line: node.line,
                            callback,
                        });
                    }
                }
            }
        }
    }
    sites
}

pub fn impact(project: &Project, target: &str) -> Vec<String> {
    let mut affected = BTreeSet::from([target.to_owned()]);
    let mut pending = vec![target.to_owned()];
    while let Some(symbol) = pending.pop() {
        for site in callers(project, &symbol) {
            let dependent = format!("{}::{}", site.module, site.function);
            if affected.insert(dependent.clone()) {
                pending.push(dependent);
            }
        }
    }
    affected.into_iter().collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticLocation {
    pub path: PathBuf,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub reason_code: String,
    pub message: String,
    pub primary: DiagnosticLocation,
    pub symbol_path: Option<String>,
    pub node_id: Option<String>,
    pub related: Vec<DiagnosticLocation>,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Manifest(String),
    Syntax(PathBuf, String),
    Semantic(String),
    Diagnostic(Box<Diagnostic>),
}

impl Error {
    pub fn diagnostic(&self) -> Option<&Diagnostic> {
        match self {
            Self::Diagnostic(diagnostic) => Some(diagnostic.as_ref()),
            _ => None,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::Manifest(s) => write!(f, "manifest: {s}"),
            Error::Syntax(path, s) => write!(f, "{}: syntax: {s}", path.display()),
            Error::Semantic(s) => write!(f, "semantic: {s}"),
            Error::Diagnostic(diagnostic) => write!(
                f,
                "{}:{}:{}: {}: {}",
                diagnostic.primary.path.display(),
                diagnostic.primary.span.line_start,
                diagnostic.primary.span.column_start,
                diagnostic.reason_code,
                diagnostic.message
            ),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub fn load_project(path: &Path) -> Result<Project, Error> {
    let project = parse_project(path)?;
    validate_semantics(&project.modules)?;
    Ok(project)
}

pub fn load_project_incremental(path: &Path, base: &ProjectSnapshot) -> Result<Project, Error> {
    let project = parse_project(path)?;
    let candidate = project_snapshot(&project)?;
    let changed_modules = changed_modules(base, &candidate);
    let changed = declarations_in_modules(base, &changed_modules);
    let mut changed = changed;
    changed.extend(declarations_in_modules(&candidate, &changed_modules));
    let mut affected = affected_declarations(base, &changed);
    affected.extend(affected_declarations(&candidate, &changed));
    validate_semantics_scoped(&project.modules, Some(&affected))?;
    Ok(project)
}

fn parse_project(path: &Path) -> Result<Project, Error> {
    if path.is_file() && path.extension().is_some_and(|extension| extension == "al") {
        let canonical = path.canonicalize()?;
        let text = fs::read_to_string(&canonical)?;
        let module =
            parse_module(&canonical, &text).map_err(|e| Error::Syntax(canonical.clone(), e))?;
        let language = module.language.clone();
        let mut modules = BTreeMap::new();
        modules.insert(module.name.clone(), module);
        return Ok(Project {
            language,
            modules,
            entry: None,
            resources: Vec::new(),
        });
    }
    let manifest_path = if path.is_dir() {
        path.join("AgentLang.toml")
    } else {
        path.to_path_buf()
    };
    let manifest = fs::read_to_string(&manifest_path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::Manifest("missing AgentLang.toml".into()),
        _ => Error::Io(e),
    })?;
    let table: toml::Value =
        toml::from_str(&manifest).map_err(|e| Error::Manifest(e.to_string()))?;
    let manifest_keys = table
        .as_table()
        .ok_or_else(|| Error::Manifest("manifest root must be a table".into()))?;
    if let Some(key) = manifest_keys.keys().find(|key| key.as_str() != "project") {
        return Err(Error::Manifest(format!("unsupported manifest key {key:?}")));
    }
    let project = table
        .get("project")
        .ok_or_else(|| Error::Manifest("missing [project]".into()))?;
    let project_table = project
        .as_table()
        .ok_or_else(|| Error::Manifest("[project] must be a table".into()))?;
    let allowed_project_keys = ["language", "sources", "entry", "resources"];
    if let Some(key) = project_table
        .keys()
        .find(|key| !allowed_project_keys.contains(&key.as_str()))
    {
        return Err(Error::Manifest(format!("unsupported project key {key:?}")));
    }
    let language = project
        .get("language")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::Manifest("language is required".into()))?;
    if !matches!(language, "0.1" | "0.2") {
        return Err(Error::Manifest(format!(
            "unsupported language {language:?}; expected 0.1 or 0.2"
        )));
    }
    let root = manifest_path
        .parent()
        .ok_or_else(|| Error::Manifest("manifest has no parent".into()))?
        .canonicalize()?;
    let mut resources = Vec::new();
    if let Some(declared) = project.get("resources") {
        let declared = declared.as_array().ok_or_else(|| {
            Error::Manifest("resources must be an array of project-relative CSS paths".into())
        })?;
        for item in declared {
            let item = item
                .as_str()
                .ok_or_else(|| Error::Manifest("resource path must be a string".into()))?;
            let rel = Path::new(item);
            if rel.is_absolute()
                || rel
                    .components()
                    .any(|c| matches!(c, Component::ParentDir | Component::RootDir))
            {
                return Err(Error::Manifest(format!(
                    "resource {item:?} must be a relative path below the manifest"
                )));
            }
            let resource = root
                .join(rel)
                .canonicalize()
                .map_err(|_| Error::Manifest(format!("resource {item:?} is missing")))?;
            if !resource.starts_with(&root)
                || !resource.is_file()
                || resource.extension().is_none_or(|ext| ext != "css")
            {
                return Err(Error::Manifest(format!(
                    "resource {item:?} must be an in-project CSS file"
                )));
            }
            if root
                .join(rel)
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
            {
                return Err(Error::Manifest(format!(
                    "resource {item:?} must not be a symlink"
                )));
            }
            if resources.contains(&resource) {
                return Err(Error::Manifest(format!("duplicate resource {item:?}")));
            }
            resources.push(resource);
        }
    }
    let sources = project
        .get("sources")
        .and_then(|v| v.as_array())
        .ok_or_else(|| Error::Manifest("sources is required".into()))?;
    let mut roots = Vec::new();
    for source in sources {
        let source = source
            .as_str()
            .ok_or_else(|| Error::Manifest("source must be a string".into()))?;
        let path = Path::new(source);
        if path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir))
        {
            return Err(Error::Manifest(format!(
                "source {source:?} must be a relative path below the manifest"
            )));
        }
        let root_source = root
            .join(path)
            .canonicalize()
            .map_err(|_| Error::Manifest(format!("source {source:?} is missing")))?;
        if !root_source.starts_with(&root) {
            return Err(Error::Manifest(format!(
                "source {source:?} escapes the project"
            )));
        }
        if !root_source.is_dir() {
            return Err(Error::Manifest(format!(
                "source {source:?} is not a directory"
            )));
        }
        if roots.contains(&root_source) {
            return Err(Error::Manifest(format!("duplicate source {:?}", source)));
        }
        roots.push(root_source);
    }
    if roots.is_empty() {
        return Err(Error::Manifest("at least one source is required".into()));
    }
    let mut files = Vec::new();
    for source in &roots {
        for file in collect_sources(source, &root, &resources)? {
            if files.contains(&file) {
                return Err(Error::Manifest(format!(
                    "duplicate source file {}",
                    file.display()
                )));
            }
            files.push(file);
        }
    }
    files.sort();
    let mut modules = BTreeMap::new();
    for file in &files {
        let text = fs::read_to_string(file)?;
        let module = parse_module(file, &text).map_err(|e| Error::Syntax(file.clone(), e))?;
        if module.language != language {
            return Err(Error::Syntax(
                file.clone(),
                format!(
                    "source declares AgentLang {}, but the project manifest selects {language}",
                    module.language
                ),
            ));
        }
        if modules.insert(module.name.clone(), module).is_some() {
            return Err(Error::Semantic(format!(
                "duplicate module declared for {:?}",
                file
            )));
        }
    }
    let entry = project
        .get("entry")
        .map(|v| {
            v.as_str()
                .ok_or_else(|| Error::Manifest("entry must be a string".into()))
                .map(str::to_owned)
        })
        .transpose()?;
    if let Some(entry) = &entry {
        let Some((module, function)) = entry.split_once("::") else {
            return Err(Error::Manifest(
                "entry must use a qualified path such as module::function".into(),
            ));
        };
        if !modules.contains_key(module) {
            return Err(Error::Semantic(format!(
                "entry module {module:?} does not exist"
            )));
        }
        if !modules[module].functions.iter().any(|f| f.name == function)
            && !modules[module].external.iter().any(|f| f.name == function)
        {
            return Err(Error::Semantic(format!(
                "entry function {entry:?} does not exist"
            )));
        }
    }
    Ok(Project {
        language: language.to_owned(),
        modules,
        entry,
        resources,
    })
}

fn changed_modules(base: &ProjectSnapshot, candidate: &ProjectSnapshot) -> BTreeSet<String> {
    let mut modules = base
        .module_revisions
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>();
    modules.extend(candidate.module_revisions.keys().cloned());
    modules.retain(|name| base.module_revisions.get(name) != candidate.module_revisions.get(name));
    modules
}

fn declarations_in_modules(
    snapshot: &ProjectSnapshot,
    modules: &BTreeSet<String>,
) -> BTreeSet<DeclarationAddress> {
    snapshot
        .declarations
        .keys()
        .filter(|declaration| modules.contains(declaration_module_path(declaration)))
        .cloned()
        .collect()
}

fn declaration_module_path(declaration: &DeclarationAddress) -> &str {
    match declaration {
        DeclarationAddress::Function(address) | DeclarationAddress::External(address) => {
            &address.module_path
        }
        DeclarationAddress::Type(address) => &address.module_path,
    }
}

fn collect_sources(
    root: &Path,
    manifest_root: &Path,
    resources: &[PathBuf],
) -> Result<Vec<PathBuf>, Error> {
    let mut files = Vec::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_symlink() {
            return Err(Error::Manifest(format!(
                "source entry {} is a symlink",
                path.display()
            )));
        }
        let canonical = path.canonicalize().map_err(|_| {
            Error::Manifest(format!("source entry {} is unreadable", path.display()))
        })?;
        if !canonical.starts_with(manifest_root) {
            return Err(Error::Manifest(format!(
                "source entry {} escapes the project",
                path.display()
            )));
        }
        if canonical.is_dir() {
            files.append(&mut collect_sources(&canonical, manifest_root, resources)?);
        } else if path.extension().is_some_and(|s| s == "al") {
            files.push(canonical);
        } else if path.extension().is_some_and(|s| s == "hum")
            || (path.extension().is_some_and(|s| s == "css") && resources.contains(&canonical))
        {
            continue;
        } else if path
            .extension()
            .is_some_and(|s| matches!(s.to_str(), Some("rs" | "c" | "cc" | "cpp" | "h" | "hpp")))
        {
            return Err(Error::Manifest(format!(
                "native application source {} is forbidden inside a source root",
                path.display()
            )));
        } else {
            return Err(Error::Manifest(format!(
                "undeclared non-AgentLang source {}",
                path.display()
            )));
        }
    }
    Ok(files)
}

fn parse_module(path: &Path, text: &str) -> Result<Module, String> {
    let mut pairs = Grammar::parse(Rule::source, text).map_err(|e| e.to_string())?;
    let source = pairs.next().unwrap();
    let mut language = None;
    let mut name = None;
    let mut module_span = None;
    let mut functions = Vec::new();
    let mut external = Vec::new();
    let mut declared_types = Vec::new();
    let mut type_spans = BTreeMap::new();
    let mut records = BTreeMap::new();
    let mut enums = BTreeMap::new();
    let mut opaque_types = BTreeSet::new();
    let mut references = Vec::new();
    let mut bodies = Vec::new();
    let mut contracts = Vec::new();
    for pair in source.into_inner() {
        match pair.as_rule() {
            Rule::header => {
                module_span = Some(SourceSpan::from_pest(pair.as_span()));
                for child in pair.into_inner() {
                    match child.as_rule() {
                        Rule::version => language = Some(child.as_str().to_owned()),
                        Rule::path => name = Some(child.as_str().to_owned()),
                        _ => {}
                    }
                }
            }
            Rule::function => {
                let (signature, body) = parse_function(pair.clone())?;
                contracts.extend(parse_contract_clauses(pair.clone(), &signature.name)?);
                functions.push(signature);
                bodies.push(body);
                collect_references(pair, &mut references);
            }
            Rule::external => {
                let signature = parse_signature(pair.clone())?;
                contracts.extend(parse_contract_clauses(pair.clone(), &signature.name)?);
                external.push(signature);
                collect_references(pair, &mut references);
            }
            Rule::record => {
                let declaration_span = SourceSpan::from_pest(pair.as_span());
                let (record_name, fields) = parse_record(pair.clone())?;
                declared_types.push(record_name.clone());
                type_spans.insert(record_name.clone(), declaration_span);
                records.insert(record_name, fields);
                collect_references(pair, &mut references);
            }
            Rule::enumeration => {
                let declaration_span = SourceSpan::from_pest(pair.as_span());
                let mut ids = pair
                    .clone()
                    .into_inner()
                    .filter(|part| part.as_rule() == Rule::id);
                let enum_name = ids
                    .next()
                    .ok_or("enum is missing its name")?
                    .as_str()
                    .to_owned();
                let mut tags = BTreeSet::new();
                for tag in ids {
                    if !tags.insert(tag.as_str().to_owned()) {
                        return Err(format!(
                            "duplicate tag {} in enum {enum_name}",
                            tag.as_str()
                        ));
                    }
                }
                declared_types.push(enum_name.clone());
                type_spans.insert(enum_name.clone(), declaration_span);
                enums.insert(enum_name, tags);
                collect_references(pair, &mut references);
            }
            Rule::opaque => {
                let declaration_span = SourceSpan::from_pest(pair.as_span());
                if let Some(type_name) = pair
                    .clone()
                    .into_inner()
                    .find(|child| child.as_rule() == Rule::id)
                {
                    declared_types.push(type_name.as_str().to_owned());
                    type_spans.insert(type_name.as_str().to_owned(), declaration_span);
                    opaque_types.insert(type_name.as_str().to_owned());
                }
                collect_references(pair, &mut references);
            }
            _ => {}
        }
    }
    let language = language.ok_or_else(|| "missing language version".to_string())?;
    let name = name.ok_or_else(|| "missing module declaration".to_string())?;
    if language == "0.1" && bodies.iter().any(|body| body.domain.is_some()) {
        return Err("language 0.1 does not support Execution Domain annotations".into());
    }
    Ok(Module {
        language,
        name,
        path: path.to_path_buf(),
        source_span: module_span.ok_or_else(|| "missing module header span".to_string())?,
        source_text: text.to_owned(),
        functions,
        external,
        declared_types,
        type_spans,
        records,
        enums,
        opaque_types,
        references,
        bodies,
        contracts,
    })
}

fn parse_record(
    pair: pest::iterators::Pair<Rule>,
) -> Result<(String, Vec<(String, String)>), String> {
    let mut parts = pair.into_inner();
    let name = parts
        .next()
        .ok_or("record is missing its name")?
        .as_str()
        .to_owned();
    let mut fields = Vec::new();
    let mut seen = HashSet::new();
    if let Some(params) = parts.next() {
        for param in params.into_inner() {
            let mut children = param.into_inner();
            let field = children
                .next()
                .ok_or("record field is missing its name")?
                .as_str();
            let ty = children
                .next()
                .ok_or("record field is missing its type")?
                .as_str();
            if !seen.insert(field.to_owned()) {
                return Err(format!("duplicate field {field} in record {name}"));
            }
            fields.push((field.to_owned(), ty.trim().to_owned()));
        }
    }
    Ok((name, fields))
}

fn parse_function(pair: pest::iterators::Pair<Rule>) -> Result<(Signature, FunctionBody), String> {
    let source_span = SourceSpan::from_pest(pair.as_span());
    let signature = parse_signature(pair.clone())?;
    let return_type = signature.returns.clone();
    let line = pair.as_span().start_pos().line_col().0;
    let mut nodes = Vec::new();
    let mut return_references = Vec::new();
    let mut return_expression = String::new();
    let mut return_source_span = None;
    let mut return_call = None;
    let mut return_calls = Vec::new();
    let mut domain = None;
    for child in pair.into_inner() {
        match child.as_rule() {
            Rule::domain_clause => {
                let value = child
                    .into_inner()
                    .next()
                    .ok_or("domain clause is missing its domain")?;
                domain = Some(match value.as_str() {
                    "compute" => ExecutionDomain::Compute,
                    "relational" => ExecutionDomain::Relational,
                    other => return Err(format!("unknown execution domain {other:?}")),
                });
            }
            Rule::node => nodes.push(parse_graph_node(child)?),
            Rule::expr => {
                return_source_span = Some(SourceSpan::from_pest(child.as_span()));
                return_expression = child.as_str().trim().to_owned();
                collect_value_references(child.clone(), &mut return_references);
                let (root_call, nested_calls) = parse_expression_calls(child)?;
                return_call = root_call;
                return_calls = nested_calls;
            }
            _ => {}
        }
    }
    Ok((
        signature.clone(),
        FunctionBody {
            function: signature.name,
            domain,
            line,
            source_span,
            return_type,
            return_source_span: return_source_span
                .ok_or_else(|| "function is missing a return expression span".to_string())?,
            parameters: signature.args,
            parameter_types: signature.arg_types,
            nodes,
            return_references,
            return_expression,
            return_call,
            return_calls,
        },
    ))
}

fn parse_expression_calls(
    pair: pest::iterators::Pair<Rule>,
) -> Result<(Option<GraphNode>, Vec<GraphNode>), String> {
    if pair.as_rule() != Rule::expr {
        return Ok((None, Vec::new()));
    }
    let mut parts = pair.clone().into_inner();
    let Some(callee) = parts.next() else {
        return Ok((None, Vec::new()));
    };
    if callee.as_rule() != Rule::path {
        let (root, mut descendants) = parse_expression_calls(callee)?;
        let mut nested = Vec::new();
        if let Some(root) = root {
            nested.push(root);
        }
        nested.append(&mut descendants);
        for child in parts {
            let (root, mut children) = parse_expression_calls(child)?;
            if let Some(root) = root {
                nested.push(root);
            }
            nested.append(&mut children);
        }
        return Ok((None, nested));
    }
    let callee_name = callee.as_str().trim().to_owned();
    let arguments = parts.collect::<Vec<_>>();
    let argument_values = arguments
        .iter()
        .map(|arg| arg.as_str().trim().to_owned())
        .collect::<Vec<_>>();
    let argument_calls = arguments
        .iter()
        .map(|arg| parse_expression_call((*arg).clone()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut nested_calls = Vec::new();
    for argument in &arguments {
        let (root, mut descendants) = parse_expression_calls((*argument).clone())?;
        if let Some(root) = root {
            nested_calls.push(root);
        }
        nested_calls.append(&mut descendants);
    }
    let mut references = Vec::new();
    let callbacks = arguments
        .iter()
        .filter(|argument| argument.as_rule() == Rule::callback)
        .filter_map(|argument| {
            argument
                .clone()
                .into_inner()
                .find(|part| part.as_rule() == Rule::path)
                .map(|path| path.as_str().trim().to_owned())
        })
        .collect::<Vec<_>>();
    let source_span = SourceSpan::from_pest(pair.as_span());
    let line = pair.as_span().start_pos().line_col().0;
    collect_value_references(pair.clone(), &mut references);
    let result_type = if callee_name == "core::eq"
        || matches!(
            callee_name.as_str(),
            "core::lt"
                | "core::le"
                | "core::gt"
                | "core::ge"
                | "core::not"
                | "core::and"
                | "core::or"
                | "core::implies"
        ) {
        "Bool".to_owned()
    } else if callee_name == "core::len" {
        "Nat".to_owned()
    } else if matches!(
        callee_name.as_str(),
        "core::add" | "core::sub" | "core::mul" | "core::rem"
    ) {
        argument_calls
            .iter()
            .flatten()
            .next()
            .map(|call| call.result_type.clone())
            .or_else(|| {
                argument_values.first().and_then(|v| {
                    if v.ends_with("u64") {
                        Some("U64".into())
                    } else if v.ends_with('n') {
                        Some("Nat".into())
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let node = GraphNode {
        id: format!("__return_{}", callee_name.replace("::", "_")),
        result_type,
        callee: callee_name,
        scalar_transfer: false,
        argument_count: argument_values.len(),
        argument_values,
        argument_calls,
        nested_calls,
        arguments: references,
        callbacks,
        after: Vec::new(),
        line,
        source_span,
    };
    Ok((Some(node), Vec::new()))
}

fn parse_expression_call(pair: pest::iterators::Pair<Rule>) -> Result<Option<GraphNode>, String> {
    let (root, mut descendants) = parse_expression_calls(pair)?;
    Ok(root.or_else(|| descendants.drain(..).next()))
}

fn parse_graph_node(pair: pest::iterators::Pair<Rule>) -> Result<GraphNode, String> {
    let source_span = SourceSpan::from_pest(pair.as_span());
    let line = pair.as_span().start_pos().line_col().0;
    let mut arguments = Vec::new();
    collect_value_references(pair.clone(), &mut arguments);
    let mut callbacks = Vec::new();
    collect_callback_references(pair.clone(), &mut callbacks);
    let mut labels = Vec::new();
    let mut result_type = None;
    let mut callee = None;
    let mut scalar_transfer = false;
    let mut argument_count = 0;
    let mut argument_values = Vec::new();
    let mut argument_calls = Vec::new();
    let mut nested_calls = Vec::new();
    for child in pair.into_inner() {
        match child.as_rule() {
            Rule::label => labels.push(child.as_str().trim_start_matches('@').to_owned()),
            Rule::ty => result_type = Some(child.as_str().trim().to_owned()),
            Rule::call => {
                let parts = child.into_inner().collect::<Vec<_>>();
                callee = parts
                    .iter()
                    .find(|part| part.as_rule() == Rule::path)
                    .map(|path| path.as_str().trim().to_owned());
                argument_values = parts
                    .iter()
                    .filter(|part| part.as_rule() != Rule::path)
                    .map(|part| part.as_str().trim().to_owned())
                    .collect();
                argument_calls = parts
                    .iter()
                    .filter(|part| part.as_rule() != Rule::path)
                    .map(|part| parse_expression_call((*part).clone()))
                    .collect::<Result<Vec<_>, _>>()?;
                nested_calls = parts
                    .iter()
                    .filter(|part| part.as_rule() != Rule::path)
                    .map(|part| parse_expression_calls((*part).clone()))
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .flat_map(|(root, mut children)| {
                        if let Some(root) = root {
                            children.push(root);
                        }
                        children
                    })
                    .collect();
                argument_count = argument_values.len();
            }
            Rule::scalar_transfer => scalar_transfer = true,
            _ => {}
        }
    }
    if labels.is_empty() {
        return Err("node is missing its label".into());
    }
    Ok(GraphNode {
        id: labels.remove(0),
        result_type: result_type.ok_or_else(|| "node is missing its result type".to_string())?,
        callee: callee.ok_or_else(|| "node is missing its call".to_string())?,
        scalar_transfer,
        argument_count,
        argument_values,
        argument_calls,
        nested_calls,
        arguments,
        callbacks,
        after: labels,
        line,
        source_span,
    })
}

fn parse_signature(pair: pest::iterators::Pair<Rule>) -> Result<Signature, String> {
    let source_span = SourceSpan::from_pest(pair.as_span());
    let behavior = pair
        .clone()
        .into_inner()
        .find(|part| part.as_rule() == Rule::behavior)
        .map(|part| -> Result<ExternalBehavior, String> {
            let mut flags = part.as_str().split_whitespace();
            let stability = match flags.next() {
                Some("stable") => ExternalStability::Stable,
                Some("variable") => ExternalStability::Variable,
                _ => return Err("external behavior is missing a stability flag".into()),
            };
            let replay = match flags.next() {
                Some("once") => ExternalReplay::Once,
                Some("idempotent") => ExternalReplay::Idempotent,
                _ => return Err("external behavior is missing a replay flag".into()),
            };
            Ok(ExternalBehavior { stability, replay })
        })
        .transpose()?;
    let signature = pair
        .into_inner()
        .find(|p| p.as_rule() == Rule::signature)
        .ok_or_else(|| "missing signature".to_string())?;
    let mut name = None;
    let mut args = Vec::new();
    let mut arg_types = Vec::new();
    let mut returns = None;
    let mut pure = false;
    let mut effects = Vec::new();
    for part in signature.into_inner() {
        match part.as_rule() {
            Rule::id => name = Some(part.as_str().to_owned()),
            Rule::params => {
                for param in part
                    .into_inner()
                    .filter(|param| param.as_rule() == Rule::param)
                {
                    let mut parameter_name = None;
                    let mut parameter_type = None;
                    for child in param.into_inner() {
                        match child.as_rule() {
                            Rule::id => parameter_name = Some(child.as_str().to_owned()),
                            Rule::ty => parameter_type = Some(child.as_str().trim().to_owned()),
                            _ => {}
                        }
                    }
                    args.push(parameter_name.ok_or_else(|| "missing parameter name".to_string())?);
                    arg_types
                        .push(parameter_type.ok_or_else(|| "missing parameter type".to_string())?);
                }
            }
            Rule::ty => returns = Some(part.as_str().trim().to_owned()),
            Rule::effects => {
                pure = part.as_str().trim() == "!pure";
                effects.extend(
                    part.into_inner()
                        .filter(|effect| effect.as_rule() == Rule::effect)
                        .map(|effect| effect.as_str().trim().to_owned()),
                );
            }
            _ => {}
        }
    }
    Ok(Signature {
        name: name.ok_or_else(|| "missing function name".to_string())?,
        args,
        arg_types,
        returns: returns.ok_or_else(|| "missing return type".to_string())?,
        pure,
        effects,
        behavior,
        source_span,
    })
}

fn parse_contract_clauses(
    declaration: pest::iterators::Pair<Rule>,
    owner: &str,
) -> Result<Vec<ContractClause>, String> {
    let mut contracts = Vec::new();
    for clause in declaration
        .into_inner()
        .filter(|part| part.as_rule() == Rule::contract)
    {
        let kind = if clause.as_str().trim_start().starts_with("requires") {
            ContractKind::Requires
        } else {
            ContractKind::Ensures
        };
        let expression = clause
            .clone()
            .into_inner()
            .find(|part| part.as_rule() == Rule::expr)
            .ok_or_else(|| "contract is missing its expression".to_string())?;
        let mut value_references = Vec::new();
        collect_value_references(expression.clone(), &mut value_references);
        let mut symbol_references = Vec::new();
        collect_references(expression, &mut symbol_references);
        contracts.push(ContractClause {
            owner: owner.to_owned(),
            kind,
            expression: clause
                .as_str()
                .trim_start_matches("requires")
                .trim_start_matches("ensures")
                .trim()
                .trim_end_matches(';')
                .trim()
                .to_owned(),
            source_span: SourceSpan::from_pest(clause.as_span()),
            value_references,
            symbol_references,
        });
    }
    Ok(contracts)
}

fn contract_diagnostic(
    module: &Module,
    clause: &ContractClause,
    reason_code: &str,
    message: String,
) -> Error {
    Error::Diagnostic(Box::new(Diagnostic {
        reason_code: reason_code.to_owned(),
        message,
        primary: DiagnosticLocation {
            path: module.path.clone(),
            span: clause.source_span.clone(),
        },
        symbol_path: Some(format!("{}::{}", module.name, clause.owner)),
        node_id: None,
        related: Vec::new(),
    }))
}

fn validate_contracts(modules: &BTreeMap<String, Module>) -> Result<(), Error> {
    const ALLOWED_CALLS: &[&str] = &[
        "core::eq",
        "core::lt",
        "core::le",
        "core::gt",
        "core::ge",
        "core::not",
        "core::and",
        "core::or",
        "core::implies",
        "core::len",
    ];
    for module in modules.values() {
        for clause in &module.contracts {
            let signature = module
                .functions
                .iter()
                .chain(&module.external)
                .find(|signature| signature.name == clause.owner)
                .expect("contract is attached to a parsed declaration");
            let fallback_body = FunctionBody {
                function: signature.name.clone(),
                domain: None,
                line: clause.source_span.line_start,
                source_span: signature.source_span.clone(),
                return_type: signature.returns.clone(),
                return_source_span: clause.source_span.clone(),
                parameters: signature.args.clone(),
                parameter_types: signature.arg_types.clone(),
                nodes: Vec::new(),
                return_references: Vec::new(),
                return_expression: String::new(),
                return_call: None,
                return_calls: Vec::new(),
            };
            let body = module
                .bodies
                .iter()
                .find(|body| body.function == clause.owner)
                .unwrap_or(&fallback_body);
            for reference in &clause.value_references {
                let root = reference
                    .trim_start_matches('@')
                    .split('.')
                    .next()
                    .unwrap_or_default();
                if clause.kind == ContractKind::Requires && root == "result" {
                    return Err(contract_diagnostic(
                        module,
                        clause,
                        "AL2202",
                        "requires contract cannot reference result".into(),
                    ));
                }
                validate_value_reference(
                    module,
                    body,
                    &HashSet::new(),
                    reference,
                    clause.source_span.line_start,
                )?;
                projected_value_type(modules, module, body, reference)?;
            }
            let parsed = Grammar::parse(Rule::expr, &clause.expression).map_err(|error| {
                contract_diagnostic(
                    module,
                    clause,
                    "AL2204",
                    format!("invalid contract expression: {error}"),
                )
            })?;
            let expression = parsed.into_iter().next().ok_or_else(|| {
                contract_diagnostic(module, clause, "AL2204", "empty contract expression".into())
            })?;
            let mut calls = Vec::new();
            collect_contract_calls(expression.clone(), &mut calls);
            if let Some(call) = calls
                .iter()
                .find(|call| !ALLOWED_CALLS.contains(&call.as_str()))
            {
                return Err(contract_diagnostic(
                    module,
                    clause,
                    "AL2203",
                    format!("unsupported contract operation {call}"),
                ));
            }
            let (root, nested) = parse_expression_calls(expression.clone())
                .map_err(|error| Error::Semantic(format!("contract parse: {error}")))?;
            let inferred = if let Some(root) = root {
                infer_expression_type(modules, module, body, &root)?
            } else if let Some(root) = nested.first() {
                infer_expression_type(modules, module, body, root)?
            } else if let Some(type_name) = simple_value_type(body, &clause.expression) {
                Some(type_name)
            } else {
                projected_value_type(modules, module, body, unparenthesized(&clause.expression))?
            };
            if inferred
                .as_ref()
                .is_none_or(|ty| canonical_type(modules, &module.name, ty) != "Bool")
            {
                return Err(contract_diagnostic(
                    module,
                    clause,
                    "AL2201",
                    format!(
                        "contract type mismatch: expected Bool, found {}",
                        inferred.unwrap_or_else(|| "unknown".into())
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn collect_contract_calls(pair: pest::iterators::Pair<Rule>, calls: &mut Vec<String>) {
    let children = pair.clone().into_inner().collect::<Vec<_>>();
    if pair.as_rule() == Rule::expr
        && let Some(callee) = children.first()
        && callee.as_rule() == Rule::path
    {
        calls.push(callee.as_str().to_owned());
    }
    for child in children {
        collect_contract_calls(child, calls);
    }
}

fn validate_value_reference(
    module: &Module,
    body: &FunctionBody,
    node_ids: &HashSet<String>,
    reference: &str,
    line: usize,
) -> Result<(), Error> {
    let root = reference
        .trim_start_matches('@')
        .split('.')
        .next()
        .unwrap_or_default();
    let valid = if reference.starts_with('@') {
        node_ids.contains(root)
    } else {
        root == "result" || body.parameters.iter().any(|parameter| parameter == root)
    };
    if valid {
        Ok(())
    } else {
        Err(Error::Semantic(format!(
            "{}:{}: unknown value reference {:?} in function {:?}",
            module.path.display(),
            line,
            reference,
            body.function
        )))
    }
}

fn collect_value_references(pair: pest::iterators::Pair<Rule>, references: &mut Vec<String>) {
    if pair.as_rule() == Rule::reference {
        references.push(pair.as_str().trim().to_owned());
        return;
    }
    for child in pair.into_inner() {
        collect_value_references(child, references);
    }
}

fn collect_callback_references(pair: pest::iterators::Pair<Rule>, callbacks: &mut Vec<String>) {
    if pair.as_rule() == Rule::callback {
        if let Some(path) = pair.into_inner().find(|part| part.as_rule() == Rule::path) {
            callbacks.push(path.as_str().trim().to_owned());
        }
        return;
    }
    for child in pair.into_inner() {
        collect_callback_references(child, callbacks);
    }
}

fn collect_references(pair: pest::iterators::Pair<Rule>, references: &mut Vec<SymbolReference>) {
    if pair.as_rule() == Rule::effect {
        return;
    }
    if pair.as_rule() == Rule::path {
        references.push(SymbolReference {
            path: pair.as_str().trim().to_owned(),
            line: pair.as_span().start_pos().line_col().0,
            source_span: SourceSpan::from_pest(pair.as_span()),
        });
        return;
    }
    for child in pair.into_inner() {
        collect_references(child, references);
    }
}

fn value_type<'a>(body: &'a FunctionBody, value: &str) -> Option<&'a str> {
    if let Some(id) = value.strip_prefix('@') {
        body.nodes
            .iter()
            .find(|node| node.id == id)
            .map(|node| node.result_type.as_str())
    } else if value == "result" {
        Some(body.return_type.as_str())
    } else {
        body.parameters
            .iter()
            .position(|parameter| parameter == value)
            .and_then(|index| body.parameter_types.get(index).map(String::as_str))
    }
}

fn projected_value_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    reference: &str,
) -> Result<Option<String>, Error> {
    let mut parts = reference.split('.');
    let root = parts.next().unwrap_or_default();
    let Some(mut ty) = value_type(body, root).map(str::to_owned) else {
        return Ok(None);
    };
    let mut origin = module.name.clone();
    for field in parts {
        let (record_module, name) = ty.rsplit_once("::").unwrap_or((&origin, &ty));
        let record = modules
            .get(record_module)
            .and_then(|source| source.records.get(name));
        let Some(fields) = record else {
            return Err(Error::Semantic(format!(
                "{}:{}: cannot project field {field} from non-record type {ty} in {}",
                module.path.display(),
                body.line,
                body.function
            )));
        };
        let field_type = fields
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, ty)| ty.clone())
            .ok_or_else(|| {
                Error::Semantic(format!(
                    "{}:{}: unknown field {field} in record {ty} in {}",
                    module.path.display(),
                    body.line,
                    body.function
                ))
            })?;
        let next_origin = record_module.to_owned();
        ty = if !field_type.contains("::")
            && record_module != module.name
            && modules
                .get(record_module)
                .is_some_and(|source| source.records.contains_key(&field_type))
        {
            format!("{record_module}::{field_type}")
        } else {
            field_type
        };
        origin = next_origin;
    }
    Ok(Some(ty))
}

fn find_callback<'a>(
    modules: &'a BTreeMap<String, Module>,
    module: &'a Module,
    name: &str,
) -> Option<&'a Signature> {
    if let Some((module_name, function_name)) = name.rsplit_once("::") {
        modules.get(module_name).and_then(|target| {
            target
                .functions
                .iter()
                .chain(&target.external)
                .find(|signature| signature.name == function_name)
        })
    } else {
        module
            .functions
            .iter()
            .chain(&module.external)
            .find(|signature| signature.name == name)
    }
}

fn generic_type_arguments<'a>(ty: &'a str, constructor: &str) -> Option<Vec<&'a str>> {
    let body = ty
        .strip_prefix(constructor)?
        .strip_prefix('<')?
        .strip_suffix('>')?;
    let mut depth = 0usize;
    let mut start = 0;
    let mut parts = Vec::new();
    for (index, character) in body.char_indices() {
        match character {
            '<' => depth += 1,
            '>' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                parts.push(body[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    parts.push(body[start..].trim());
    Some(parts)
}

fn canonical_type(modules: &BTreeMap<String, Module>, origin: &str, ty: &str) -> String {
    for (constructor, arity) in [("List", 1), ("Result", 2)] {
        if let Some(parts) =
            generic_type_arguments(ty, constructor).filter(|parts| parts.len() == arity)
        {
            return format!(
                "{constructor}<{}>",
                parts
                    .into_iter()
                    .map(|part| canonical_type(modules, origin, part))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    if !ty.contains("::")
        && modules
            .get(origin)
            .is_some_and(|module| module.declared_types.iter().any(|name| name == ty))
    {
        format!("{origin}::{ty}")
    } else {
        ty.to_owned()
    }
}

fn validate_result_injection(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    let payload = generic_type_arguments(&node.result_type, "Result")
        .filter(|parts| parts.len() == 2)
        .map(|parts| {
            if node.callee == "core::ok" {
                parts[0]
            } else {
                parts[1]
            }
        });
    if let (Some(expected), Some(Some(nested))) = (payload, node.argument_calls.first()) {
        actual[0] = infer_return_expression_type(
            ReturnExpressionContext {
                modules,
                module,
                body,
                expected,
            },
            nested,
        )?;
    }
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let valid = node.argument_count == 1
        && node.callbacks.is_empty()
        && payload.is_some_and(|expected| {
            actual.first().and_then(Option::as_deref).is_some_and(|ty| {
                canonical_type(modules, &module.name, ty)
                    == canonical_type(modules, &module.name, expected)
            })
        });
    if !valid {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for {} in {}: input {:?}, result {}",
            module.path.display(),
            node.line,
            node.callee,
            body.function,
            actual,
            node.result_type
        )));
    }
    Ok(())
}

fn callback_parameter_types(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    callback_name: &str,
) -> Option<Vec<String>> {
    let callback = find_callback(modules, module, callback_name)?;
    let origin = callback_name
        .rsplit_once("::")
        .map_or(module.name.as_str(), |(path, _)| path);
    Some(
        callback
            .arg_types
            .iter()
            .map(|input| canonical_type(modules, origin, input))
            .collect(),
    )
}

fn callback_input_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    callback_name: &str,
) -> Option<String> {
    let parameters = callback_parameter_types(modules, module, callback_name)?;
    let [input] = parameters.as_slice() else {
        return None;
    };
    Some(input.clone())
}

fn case_result_callback_payloads(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    node: &GraphNode,
) -> Option<[String; 2]> {
    let [success_name, failure_name] = node.callbacks.as_slice() else {
        return None;
    };
    Some([
        callback_input_type(modules, module, success_name)?,
        callback_input_type(modules, module, failure_name)?,
    ])
}

fn choose_callback_input_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    node: &GraphNode,
) -> Option<String> {
    let [true_name, false_name] = node.callbacks.as_slice() else {
        return None;
    };
    let true_input = callback_input_type(modules, module, true_name)?;
    let false_input = callback_input_type(modules, module, false_name)?;
    (true_input == false_input).then_some(true_input)
}

fn validate_case_result_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    if let (Some(payloads), Some(Some(nested)), Some(first_actual)) = (
        case_result_callback_payloads(modules, module, node),
        node.argument_calls.first(),
        actual.first_mut(),
    ) {
        let expected = format!("Result<{}, {}>", payloads[0], payloads[1]);
        *first_actual = infer_return_expression_type(
            ReturnExpressionContext {
                modules,
                module,
                body,
                expected: &expected,
            },
            nested,
        )?;
    }
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let payloads = actual
        .first()
        .and_then(Option::as_deref)
        .and_then(|ty| generic_type_arguments(ty, "Result"))
        .filter(|parts| parts.len() == 2);
    let valid = node.argument_count == 3
        && node.callbacks.len() == 2
        && payloads.as_ref().is_some_and(|parts| {
            node.callbacks.iter().zip(parts).all(|(name, part)| {
                let origin = name
                    .rsplit_once("::")
                    .map_or(module.name.as_str(), |(path, _)| path);
                find_callback(modules, module, name).is_some_and(|branch| {
                    branch.arg_types.len() == 1
                        && canonical_type(modules, origin, &branch.arg_types[0])
                            == canonical_type(modules, &module.name, part)
                        && canonical_type(modules, origin, &branch.returns)
                            == canonical_type(modules, &module.name, &node.result_type)
                })
            })
        });
    if !valid {
        return Err(Error::Semantic(format!(
            "{}:{}: callback signature mismatch for core::case_result in {}: input {:?}, callbacks {:?}, result {}",
            module.path.display(),
            node.line,
            body.function,
            actual,
            node.callbacks,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_choose_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    if let (Some(expected), Some(Some(nested)), Some(value_type)) = (
        choose_callback_input_type(modules, module, node),
        node.argument_calls.get(1),
        actual.get_mut(1),
    ) {
        *value_type = infer_return_expression_type(
            ReturnExpressionContext {
                modules,
                module,
                body,
                expected: &expected,
            },
            nested,
        )?;
    }
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let payload = actual.get(1).and_then(Option::as_deref);
    let branches_match = node.callbacks.iter().all(|name| {
        let expected = payload.map(|ty| canonical_type(modules, &module.name, ty));
        find_callback(modules, module, name).is_some_and(|branch| {
            branch.arg_types.len() == 1
                && callback_input_type(modules, module, name).as_deref() == expected.as_deref()
                && callback_output_type(modules, module, name).as_deref()
                    == Some(canonical_type(modules, &module.name, &node.result_type).as_str())
        })
    });
    if node.argument_count != 4
        || node.callbacks.len() != 2
        || actual.first().and_then(Option::as_deref) != Some("Bool")
        || !branches_match
    {
        return Err(Error::Semantic(format!(
            "{}:{}: callback signature mismatch for core::choose in {}: arguments {:?}, branches {:?}, result {}",
            module.path.display(),
            node.line,
            body.function,
            actual,
            node.callbacks,
            node.result_type
        )));
    }
    Ok(())
}

fn callback_output_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    callback_name: &str,
) -> Option<String> {
    let callback = find_callback(modules, module, callback_name)?;
    let origin = callback_name
        .rsplit_once("::")
        .map_or(module.name.as_str(), |(path, _)| path);
    Some(canonical_type(modules, origin, &callback.returns))
}

fn iterate_while_callback_state(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    node: &GraphNode,
) -> Option<String> {
    let [predicate_name, step_name] = node.callbacks.as_slice() else {
        return None;
    };
    let predicate_state = callback_input_type(modules, module, predicate_name)?;
    let step_state = callback_input_type(modules, module, step_name)?;
    (predicate_state == step_state).then_some(predicate_state)
}

fn validate_iterate_while_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    if let (Some(expected), Some(Some(nested)), Some(state_type)) = (
        iterate_while_callback_state(modules, module, node),
        node.argument_calls.first(),
        actual.first_mut(),
    ) {
        *state_type = infer_return_expression_type(
            ReturnExpressionContext {
                modules,
                module,
                body,
                expected: &expected,
            },
            nested,
        )?;
    }
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let state = actual
        .first()
        .and_then(Option::as_deref)
        .map(|ty| canonical_type(modules, &module.name, ty));
    let predicate = node.callbacks.first();
    let step = node.callbacks.get(1);
    let valid = node.argument_count == 3
        && node.callbacks.len() == 2
        && state.as_ref().is_some_and(|state| {
            predicate
                .and_then(|name| callback_input_type(modules, module, name))
                .as_ref()
                == Some(state)
                && predicate
                    .and_then(|name| callback_output_type(modules, module, name))
                    .as_deref()
                    == Some("Bool")
                && step
                    .and_then(|name| callback_input_type(modules, module, name))
                    .as_ref()
                    == Some(state)
                && step
                    .and_then(|name| callback_output_type(modules, module, name))
                    .as_ref()
                    == Some(state)
                && *state == canonical_type(modules, &module.name, &node.result_type)
        });
    if !valid {
        return Err(Error::Semantic(format!(
            "{}:{}: callback signature mismatch for core::iterate_while in {}: state {:?}, callbacks {:?}, result {}",
            module.path.display(),
            node.line,
            body.function,
            state,
            node.callbacks,
            node.result_type
        )));
    }
    Ok(())
}

fn fold_seed_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    node: &GraphNode,
) -> Option<String> {
    let [callback_name] = node.callbacks.as_slice() else {
        return None;
    };
    let parameters = callback_parameter_types(modules, module, callback_name)?;
    let [seed, _element] = parameters.as_slice() else {
        return None;
    };
    (callback_output_type(modules, module, callback_name)?.as_str() == seed).then(|| seed.clone())
}

fn validate_fold_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    if let (Some(expected), Some(Some(nested)), Some(seed)) = (
        fold_seed_type(modules, module, node),
        node.argument_calls.get(1),
        actual.get_mut(1),
    ) {
        *seed = infer_return_expression_type(
            ReturnExpressionContext {
                modules,
                module,
                body,
                expected: &expected,
            },
            nested,
        )?;
    }
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let element = actual
        .first()
        .and_then(Option::as_deref)
        .and_then(|ty| generic_type_arguments(ty, "List"))
        .and_then(|parts| parts.first().copied())
        .map(|ty| canonical_type(modules, &module.name, ty));
    let seed = actual
        .get(1)
        .and_then(Option::as_deref)
        .map(|ty| canonical_type(modules, &module.name, ty));
    let callback_matches = node.callbacks.first().is_some_and(|name| {
        callback_parameter_types(modules, module, name).is_some_and(|parameters| {
            parameters.len() == 2
                && Some(parameters[0].as_str()) == seed.as_deref()
                && Some(parameters[1].as_str()) == element.as_deref()
                && callback_output_type(modules, module, name).as_ref() == seed.as_ref()
        })
    });
    let valid = node.argument_count == 3
        && node.callbacks.len() == 1
        && element.is_some()
        && seed.is_some()
        && callback_matches
        && seed.as_deref()
            == Some(canonical_type(modules, &module.name, &node.result_type).as_str());
    if !valid {
        return Err(Error::Semantic(format!(
            "{}:{}: callback signature mismatch for core::fold in {}: list element {:?}, seed {:?}, callback {:?}, result {}",
            module.path.display(),
            node.line,
            body.function,
            element,
            seed,
            node.callbacks,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_list_callback_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let operation = node.callee.as_str();
    if node.argument_count != 2 || node.arguments.len() != 1 || node.callbacks.len() != 1 {
        return Err(Error::Semantic(format!(
            "{}:{}: {operation} expects one list and one callback in {:?}",
            module.path.display(),
            node.line,
            body.function
        )));
    }
    let input_type = value_type(body, &node.arguments[0]);
    let input_element = input_type
        .and_then(|ty| ty.strip_prefix("List<"))
        .and_then(|ty| ty.strip_suffix('>'));
    let callback_name = &node.callbacks[0];
    let Some(callback) = find_callback(modules, module, callback_name) else {
        // The normal symbol-resolution pass reports the missing target with its source span.
        return Ok(());
    };
    let expected_return = if operation == "core::filter" {
        "Bool"
    } else {
        callback.returns.as_str()
    };
    let expected_result = if operation == "core::filter" {
        input_type.unwrap_or("List<T>").to_owned()
    } else {
        format!("List<{}>", callback.returns)
    };
    let compatible = input_element
        .is_some_and(|element| callback.arg_types.as_slice() == [element])
        && callback.returns == expected_return;
    if !compatible || node.result_type != expected_result {
        return Err(Error::Semantic(format!(
            "{}:{}: callback signature mismatch for {operation} callback {:?}: expected ({}) -> {} and result {}, found ({:?}) -> {} and result {}",
            module.path.display(),
            node.line,
            callback_name,
            input_element.unwrap_or("element of List<T>"),
            expected_return,
            expected_result,
            callback.arg_types,
            callback.returns,
            node.result_type,
        )));
    }
    Ok(())
}

fn infer_node_argument_calls(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
    actual: &mut [Option<String>],
) -> Result<(), Error> {
    infer_node_argument_calls_with_expected(modules, module, body, node, actual, None)
}

fn infer_node_argument_calls_with_expected(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
    actual: &mut [Option<String>],
    expected_types: Option<&[String]>,
) -> Result<(), Error> {
    for (index, nested) in node.argument_calls.iter().enumerate() {
        if actual.get(index).is_some_and(Option::is_none)
            && let Some(nested) = nested
        {
            actual[index] =
                if let Some(expected) = expected_types.and_then(|types| types.get(index)) {
                    infer_return_expression_type(
                        ReturnExpressionContext {
                            modules,
                            module,
                            body,
                            expected,
                        },
                        nested,
                    )?
                } else {
                    infer_expression_type(modules, module, body, nested)?
                };
        }
    }
    Ok(())
}

fn infer_list_callback_expression_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    expression: &GraphNode,
    actual: &[Option<String>],
) -> Result<Option<String>, Error> {
    let operation = expression.callee.as_str();
    if !matches!(operation, "core::filter" | "core::map") {
        return Ok(None);
    }
    let Some(input_type) = actual.first().and_then(Option::as_deref) else {
        return Ok(None);
    };
    let Some(elements) =
        generic_type_arguments(input_type, "List").filter(|parts| parts.len() == 1)
    else {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for nested {operation} in {}: expected one List<T> input and one callback, found {:?}",
            module.path.display(),
            expression.line,
            body.function,
            actual
        )));
    };
    let element_type = elements[0];
    if expression.argument_count != 2 || actual.len() != 2 || expression.callbacks.len() != 1 {
        return Err(Error::Semantic(format!(
            "{}:{}: nested {operation} in {} expects one list and one callback",
            module.path.display(),
            expression.line,
            body.function
        )));
    }
    let callback_name = &expression.callbacks[0];
    let Some(callback) = find_callback(modules, module, callback_name) else {
        return Err(Error::Semantic(format!(
            "{}:{}: unknown callback {callback_name} for nested {operation} in {}",
            module.path.display(),
            expression.line,
            body.function
        )));
    };
    let callback_origin = callback_name
        .rsplit_once("::")
        .map_or(module.name.as_str(), |(path, _)| path);
    let callback_accepts_element = callback.arg_types.as_slice() == [element_type]
        || (callback.arg_types.len() == 1
            && canonical_type(modules, callback_origin, &callback.arg_types[0])
                == canonical_type(modules, &module.name, element_type));
    let callback_returns_valid_type = if operation == "core::filter" {
        canonical_type(modules, callback_origin, &callback.returns) == "Bool"
    } else {
        true
    };
    if !callback_accepts_element || !callback_returns_valid_type {
        let expected_return = if operation == "core::filter" {
            "Bool"
        } else {
            "any declared type"
        };
        return Err(Error::Semantic(format!(
            "{}:{}: callback signature mismatch for nested {operation} callback {callback_name}: expected ({element_type}) -> {expected_return}, found ({:?}) -> {}",
            module.path.display(),
            expression.line,
            callback.arg_types,
            callback.returns
        )));
    }
    let result_type = if operation == "core::filter" {
        canonical_type(modules, &module.name, input_type)
    } else {
        format!(
            "List<{}>",
            canonical_type(modules, callback_origin, &callback.returns)
        )
    };
    Ok(Some(result_type))
}

fn higher_order_return_result_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    expression: &GraphNode,
) -> Option<Option<String>> {
    let result_type = match expression.callee.as_str() {
        "core::case_result" | "core::choose" => expression
            .callbacks
            .first()
            .and_then(|name| callback_output_type(modules, module, name)),
        "core::iterate_while" => iterate_while_callback_state(modules, module, expression),
        "core::fold" => fold_seed_type(modules, module, expression),
        _ => return None,
    };
    Some(result_type)
}

fn validate_higher_order_return(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    expression: &GraphNode,
) -> Result<(), Error> {
    match expression.callee.as_str() {
        "core::case_result" => validate_case_result_node(modules, module, body, expression),
        "core::choose" => validate_choose_node(modules, module, body, expression),
        "core::iterate_while" => validate_iterate_while_node(modules, module, body, expression),
        "core::fold" => validate_fold_node(modules, module, body, expression),
        _ => Ok(()),
    }
}

fn infer_expression_type(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    expression: &GraphNode,
) -> Result<Option<String>, Error> {
    let expected_types = find_callback(modules, module, &expression.callee).map(|signature| {
        let origin = expression
            .callee
            .rsplit_once("::")
            .map_or(module.name.as_str(), |(path, _)| path);
        signature
            .arg_types
            .iter()
            .map(|expected| canonical_type(modules, origin, expected))
            .collect::<Vec<_>>()
    });
    let mut actual = node_argument_types(modules, module, body, expression)?;
    infer_node_argument_calls_with_expected(
        modules,
        module,
        body,
        expression,
        &mut actual,
        expected_types.as_deref(),
    )?;
    let callee = expression.callee.as_str();
    let mut typed_expression = expression.clone();
    let result = if let Some(list_type) =
        infer_list_callback_expression_type(modules, module, body, expression, &actual)?
    {
        typed_expression.result_type = list_type.clone();
        Some(list_type)
    } else if callee == "core::eq" {
        typed_expression.result_type = "Bool".to_owned();
        validate_equality_node(modules, module, body, &typed_expression)?;
        Some("Bool".to_owned())
    } else if matches!(callee, "core::lt" | "core::le" | "core::gt" | "core::ge") {
        typed_expression.result_type = "Bool".to_owned();
        validate_numeric_node(modules, module, body, &typed_expression, true)?;
        Some("Bool".to_owned())
    } else if matches!(
        callee,
        "core::add" | "core::sub" | "core::mul" | "core::rem"
    ) {
        typed_expression.result_type = actual.first().and_then(Clone::clone).unwrap_or_default();
        validate_numeric_node(modules, module, body, &typed_expression, false)?;
        actual.first().and_then(Clone::clone)
    } else if matches!(
        callee,
        "core::not" | "core::and" | "core::or" | "core::implies"
    ) {
        typed_expression.result_type = "Bool".to_owned();
        validate_boolean_node(modules, module, body, &typed_expression)?;
        Some("Bool".to_owned())
    } else if callee == "core::len" {
        typed_expression.result_type = "Nat".to_owned();
        validate_len_node(modules, module, body, &typed_expression)?;
        Some("Nat".to_owned())
    } else if let Some(result_type) =
        higher_order_return_result_type(modules, module, &typed_expression)
    {
        typed_expression.result_type = result_type.clone().unwrap_or_default();
        validate_higher_order_return(modules, module, body, &typed_expression)?;
        result_type
    } else if matches!(
        callee,
        "core::checked_add" | "core::checked_sub" | "core::checked_mul"
    ) {
        typed_expression.result_type = "Result<U64, Unit>".to_owned();
        validate_checked_arithmetic(modules, module, body, &typed_expression)?;
        Some("Result<U64, Unit>".to_owned())
    } else if let Some(signature) = find_callback(modules, module, callee) {
        let origin = callee
            .rsplit_once("::")
            .map_or(module.name.as_str(), |(path, _)| path);
        let matches_arguments = actual.len() == signature.arg_types.len()
            && actual
                .iter()
                .zip(&signature.arg_types)
                .all(|(found, expected)| {
                    found.as_deref().is_some_and(|found| {
                        canonical_type(modules, &module.name, found)
                            == canonical_type(modules, origin, expected)
                    })
                });
        if !matches_arguments {
            return Err(Error::Semantic(format!(
                "{}:{}: type mismatch for nested call {} in {}: expected {:?}, found {:?}",
                module.path.display(),
                expression.line,
                callee,
                body.function,
                signature.arg_types,
                actual
            )));
        }
        Some(canonical_type(modules, origin, &signature.returns))
    } else {
        return Ok(None);
    };
    Ok(result)
}

struct ReturnExpressionContext<'a> {
    modules: &'a BTreeMap<String, Module>,
    module: &'a Module,
    body: &'a FunctionBody,
    expected: &'a str,
}

fn infer_return_expression_type(
    context: ReturnExpressionContext<'_>,
    expression: &GraphNode,
) -> Result<Option<String>, Error> {
    if matches!(expression.callee.as_str(), "core::ok" | "core::err") {
        let mut constrained = expression.clone();
        constrained.result_type = context.expected.to_owned();
        validate_result_injection(context.modules, context.module, context.body, &constrained)
            .map_err(|error| {
                node_validation_error(
                    error,
                    NodeDiagnosticContext {
                        modules: context.modules,
                        module: context.module,
                        body: context.body,
                        node: &constrained,
                    },
                )
            })?;
        return Ok(Some(context.expected.to_owned()));
    }
    let record_path = expression
        .callee
        .rsplit_once("::")
        .unwrap_or((&context.module.name, expression.callee.as_str()));
    let is_record_constructor = context
        .modules
        .get(record_path.0)
        .is_some_and(|module| module.records.contains_key(record_path.1));
    let is_enum_constructor =
        enum_path(context.modules, context.module, &expression.callee).is_some();
    if is_record_constructor || is_enum_constructor {
        let mut constrained = expression.clone();
        constrained.result_type = context.expected.to_owned();
        let validation = if is_record_constructor {
            validate_record_constructor(context.modules, context.module, context.body, &constrained)
        } else {
            validate_enum_constructor(context.modules, context.module, context.body, &constrained)
        };
        validation.map_err(|error| {
            node_validation_error(
                error,
                NodeDiagnosticContext {
                    modules: context.modules,
                    module: context.module,
                    body: context.body,
                    node: &constrained,
                },
            )
        })?;
        return Ok(Some(context.expected.to_owned()));
    }
    infer_expression_type(context.modules, context.module, context.body, expression)
}

fn simple_value_type(body: &FunctionBody, value: &str) -> Option<String> {
    let value = unparenthesized(value);
    if let Some(ty) = value_type(body, value) {
        return Some(ty.to_owned());
    }
    match value {
        "true" | "false" => Some("Bool".into()),
        "unit" => Some("Unit".into()),
        _ if value.starts_with('"') && value.ends_with('"') => Some("Text".into()),
        _ if value.ends_with("u64") => Some("U64".into()),
        _ if value.ends_with('n') => Some("Nat".into()),
        _ => None,
    }
}

fn unparenthesized(value: &str) -> &str {
    let mut value = value.trim();
    loop {
        if !value.starts_with('(') || !value.ends_with(')') {
            return value;
        }
        let mut depth = 0usize;
        let mut wraps_all = true;
        for (index, character) in value.char_indices() {
            match character {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && index + character.len_utf8() != value.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !wraps_all || depth != 0 {
            return value;
        }
        value = value[1..value.len() - 1].trim();
    }
}

fn node_argument_types(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<Vec<Option<String>>, Error> {
    node.argument_values
        .iter()
        .map(|argument| {
            if node.arguments.iter().any(|reference| reference == argument) {
                projected_value_type(modules, module, body, argument)
            } else {
                Ok(simple_value_type(body, argument))
            }
        })
        .collect()
}

fn contains_opaque_type(
    modules: &BTreeMap<String, Module>,
    origin: &str,
    ty: &str,
    seen: &mut HashSet<String>,
) -> bool {
    for constructor in ["List", "Result"] {
        if let Some(parts) = generic_type_arguments(ty, constructor) {
            return parts
                .iter()
                .any(|part| contains_opaque_type(modules, origin, part, seen));
        }
    }
    let canonical = canonical_type(modules, origin, ty);
    let Some((path, name)) = canonical.rsplit_once("::") else {
        return false;
    };
    let Some(target) = modules.get(path) else {
        return false;
    };
    if target.opaque_types.contains(name) {
        return true;
    }
    seen.insert(canonical.clone())
        && target.records.get(name).is_some_and(|fields| {
            fields
                .iter()
                .any(|(_, field_type)| contains_opaque_type(modules, path, field_type, seen))
        })
}

fn validate_equality_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let compatible = matches!(actual.as_slice(), [Some(left), Some(right)]
        if canonical_type(modules, &module.name, left) == canonical_type(modules, &module.name, right));
    if actual
        .first()
        .and_then(Option::as_deref)
        .is_some_and(|ty| contains_opaque_type(modules, &module.name, ty, &mut HashSet::new()))
    {
        return Err(Error::Semantic(format!(
            "{}:{}: core::eq cannot compare opaque values in {}",
            module.path.display(),
            node.line,
            body.function
        )));
    }
    if !compatible || !node.callbacks.is_empty() || node.result_type != "Bool" {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for core::eq in {}: expected two equal operands and Bool result, found {:?} -> {}",
            module.path.display(),
            node.line,
            body.function,
            actual,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_numeric_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
    comparison: bool,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let uniform = matches!(actual.as_slice(), [Some(left), Some(right)] if (left == "U64" || left == "Nat") && left == right);
    let expected_result = if comparison {
        "Bool"
    } else {
        actual
            .first()
            .and_then(Option::as_deref)
            .unwrap_or("U64 or Nat")
    };
    if !uniform || !node.callbacks.is_empty() || node.result_type != expected_result {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for {} in {}: expected two uniform U64 or Nat operands and {expected_result} result, found {:?} -> {}",
            module.path.display(),
            node.line,
            node.callee,
            body.function,
            actual,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_checked_arithmetic(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    if !matches!(actual.as_slice(), [Some(left), Some(right)] if left == "U64" && right == "U64")
        || !node.callbacks.is_empty()
        || node.result_type != "Result<U64, Unit>"
    {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for {} in {}: expected U64, U64 -> Result<U64, Unit>, found {:?} -> {}",
            module.path.display(),
            node.line,
            node.callee,
            body.function,
            actual,
            node.result_type
        )));
    }
    Ok(())
}

fn enum_path<'a>(
    modules: &'a BTreeMap<String, Module>,
    module: &'a Module,
    path: &'a str,
) -> Option<(&'a str, &'a str)> {
    let (parent, _) = path.rsplit_once("::")?;
    let (origin, name) = parent.rsplit_once("::").unwrap_or((&module.name, parent));
    modules
        .get(origin)?
        .enums
        .contains_key(name)
        .then_some((origin, name))
}

fn validate_enum_constructor(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let Some((origin, name)) = enum_path(modules, module, &node.callee) else {
        return Ok(());
    };
    let tag = node
        .callee
        .rsplit_once("::")
        .expect("enum path was resolved")
        .1;
    if !modules[origin].enums[name].contains(tag) {
        return Err(Error::Semantic(format!(
            "{}:{}: unknown enum tag {} in {}",
            module.path.display(),
            node.line,
            node.callee,
            body.function
        )));
    }
    if node.argument_count != 0
        || !node.callbacks.is_empty()
        || canonical_type(modules, &module.name, &node.result_type) != format!("{origin}::{name}")
    {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for enum constructor {} in {}: expected no arguments and {}::{}, found {} argument(s) -> {}",
            module.path.display(),
            node.line,
            node.callee,
            body.function,
            origin,
            name,
            node.argument_count,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_record_constructor(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let (origin, name) = node
        .callee
        .rsplit_once("::")
        .unwrap_or((&module.name, &node.callee));
    let Some(fields) = modules
        .get(origin)
        .and_then(|source| source.records.get(name))
    else {
        return Ok(());
    };
    let expected_types = fields
        .iter()
        .map(|(_, expected)| canonical_type(modules, origin, expected))
        .collect::<Vec<_>>();
    let mut actual = node_argument_types(modules, module, body, node)?;
    infer_node_argument_calls_with_expected(
        modules,
        module,
        body,
        node,
        &mut actual,
        Some(&expected_types),
    )?;
    let matching = actual.len() == fields.len()
        && actual.iter().zip(fields).all(|(value, (_, expected))| {
            value.as_deref().is_some_and(|value| {
                canonical_type(modules, &module.name, value)
                    == canonical_type(modules, origin, expected)
            })
        });
    if !matching
        || !node.callbacks.is_empty()
        || canonical_type(modules, &module.name, &node.result_type) != format!("{origin}::{name}")
    {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for record constructor {} in {}: expected {:?} -> {}::{}, found {:?} -> {}",
            module.path.display(),
            node.line,
            node.callee,
            body.function,
            fields,
            origin,
            name,
            actual,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_direct_call(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let Some(signature) = find_callback(modules, module, &node.callee) else {
        return Ok(());
    };
    let callee_origin = node
        .callee
        .rsplit_once("::")
        .map_or(module.name.as_str(), |(path, _)| path);
    let expected_types = signature
        .arg_types
        .iter()
        .map(|expected| canonical_type(modules, callee_origin, expected))
        .collect::<Vec<_>>();
    let mut actual = node_argument_types(modules, module, body, node)?;
    infer_node_argument_calls_with_expected(
        modules,
        module,
        body,
        node,
        &mut actual,
        Some(&expected_types),
    )?;
    let matching_inputs = actual.len() == signature.arg_types.len()
        && actual
            .iter()
            .zip(&signature.arg_types)
            .all(|(actual, expected)| {
                actual.as_deref().is_some_and(|actual| {
                    canonical_type(modules, &module.name, actual)
                        == canonical_type(modules, callee_origin, expected)
                })
            });
    if !matching_inputs
        || !node.callbacks.is_empty()
        || canonical_type(modules, &module.name, &node.result_type)
            != canonical_type(modules, callee_origin, &signature.returns)
    {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for call {} in {}: expected {:?} -> {}, found {:?} -> {}",
            module.path.display(),
            node.line,
            node.callee,
            body.function,
            signature.arg_types,
            signature.returns,
            actual,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_boolean_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let expected_arity = if node.callee == "core::not" { 1 } else { 2 };
    let mut argument_types = Vec::with_capacity(node.argument_values.len());
    for value in &node.argument_values {
        let value = unparenthesized(value);
        let inferred = simple_value_type(body, value);
        argument_types.push(match inferred {
            Some(ty) => Some(ty),
            None => projected_value_type(modules, module, body, value)?,
        });
    }
    for (index, nested) in node.argument_calls.iter().enumerate() {
        if argument_types.get(index).is_some_and(Option::is_none)
            && let Some(nested) = nested
        {
            argument_types[index] = infer_expression_type(modules, module, body, nested)?;
        }
    }
    if node.argument_count != expected_arity
        || !node.callbacks.is_empty()
        || argument_types.len() != expected_arity
        || argument_types
            .iter()
            .any(|ty| ty.as_deref() != Some("Bool"))
        || node.result_type != "Bool"
    {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for {}: expected {} Bool input(s) and Bool result, found {:?} -> {}",
            module.path.display(),
            node.line,
            node.callee,
            expected_arity,
            argument_types,
            node.result_type
        )));
    }
    Ok(())
}

fn validate_len_node(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
) -> Result<(), Error> {
    let mut actual = node_argument_types(modules, module, body, node)?;
    infer_node_argument_calls(modules, module, body, node, &mut actual)?;
    let is_list = matches!(actual.as_slice(), [Some(ty)] if generic_type_arguments(ty, "List")
        .is_some_and(|parts| parts.len() == 1));
    if !is_list || !node.callbacks.is_empty() || node.result_type != "Nat" {
        return Err(Error::Semantic(format!(
            "{}:{}: type mismatch for core::len: expected one List<T> input and Nat result, found {:?} -> {}",
            module.path.display(),
            node.line,
            actual,
            node.result_type
        )));
    }
    Ok(())
}

fn qualified_effect(module: &Module, effect: &str) -> String {
    let (mode, rest) = effect.split_once('(').expect("parsed effect has a mode");
    let resource = rest
        .strip_suffix(')')
        .expect("parsed effect has a closing parenthesis");
    if resource.contains("::") {
        effect.to_owned()
    } else {
        format!("{mode}({}::{resource})", module.name)
    }
}

fn check_callee_effects(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    callee: &str,
    node: &GraphNode,
) -> Result<(), Error> {
    let Some(signature) = find_callback(modules, module, callee) else {
        return Ok(());
    };
    let callee_module = callee
        .rsplit_once("::")
        .and_then(|(path, _)| modules.get(path))
        .unwrap_or(module);
    let caller = module
        .functions
        .iter()
        .find(|signature| signature.name == body.function)
        .expect("body belongs to a parsed function");
    let allowed = caller
        .effects
        .iter()
        .map(|effect| qualified_effect(module, effect))
        .collect::<HashSet<_>>();
    for effect in &signature.effects {
        let required = qualified_effect(callee_module, effect);
        if !allowed.contains(&required) {
            return Err(Error::Diagnostic(Box::new(Diagnostic {
                reason_code: "AL3006".into(),
                message: format!(
                    "undeclared effect {required} from {callee} in {}",
                    body.function
                ),
                primary: DiagnosticLocation {
                    path: module.path.clone(),
                    span: node.source_span.clone(),
                },
                symbol_path: Some(format!("{}::{}", module.name, body.function)),
                node_id: Some(node.id.clone()),
                related: vec![DiagnosticLocation {
                    path: callee_module.path.clone(),
                    span: signature.source_span.clone(),
                }],
            })));
        }
    }
    Ok(())
}

fn node_effects(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    node: &GraphNode,
) -> Vec<String> {
    let mut calls = Vec::new();
    append_graph_nodes(node, &mut HashSet::new(), &mut calls);
    let mut effects = Vec::new();
    for call in calls {
        for callee in std::iter::once(&call.callee).chain(call.callbacks.iter()) {
            let Some(signature) = find_callback(modules, module, callee) else {
                continue;
            };
            let origin = callee
                .rsplit_once("::")
                .and_then(|(path, _)| modules.get(path))
                .unwrap_or(module);
            effects.extend(
                signature
                    .effects
                    .iter()
                    .map(|effect| qualified_effect(origin, effect)),
            );
        }
    }
    effects
}

fn reachable(outgoing: &BTreeMap<String, Vec<String>>, source: &str, target: &str) -> bool {
    let mut pending = vec![source];
    let mut seen = HashSet::new();
    while let Some(next) = pending.pop() {
        if !seen.insert(next) {
            continue;
        }
        for successor in outgoing.get(next).into_iter().flatten() {
            if successor == target {
                return true;
            }
            pending.push(successor);
        }
    }
    false
}

fn validate_effect_order(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    outgoing: &BTreeMap<String, Vec<String>>,
) -> Result<(), Error> {
    for (position, left) in body.nodes.iter().enumerate() {
        let left_effects = node_effects(modules, module, left);
        for right in body.nodes.iter().skip(position + 1) {
            if reachable(outgoing, &left.id, &right.id) || reachable(outgoing, &right.id, &left.id)
            {
                continue;
            }
            let right_effects = node_effects(modules, module, right);
            for first in &left_effects {
                for second in &right_effects {
                    let (first_mode, first_resource) =
                        first.split_once('(').expect("parsed effect has a mode");
                    let (second_mode, second_resource) =
                        second.split_once('(').expect("parsed effect has a mode");
                    if first_resource == second_resource
                        && (first_mode != "read" || second_mode != "read")
                    {
                        return Err(Error::Diagnostic(Box::new(Diagnostic {
                            reason_code: "AL3005".into(),
                            message: format!(
                                "unordered conflicting effects between @{} and @{} in {}: {} versus {}",
                                left.id, right.id, body.function, first, second
                            ),
                            primary: DiagnosticLocation {
                                path: module.path.clone(),
                                span: right.source_span.clone(),
                            },
                            symbol_path: Some(format!("{}::{}", module.name, body.function)),
                            node_id: Some(right.id.clone()),
                            related: vec![DiagnosticLocation {
                                path: module.path.clone(),
                                span: left.source_span.clone(),
                            }],
                        })));
                    }
                }
            }
        }
    }
    Ok(())
}

fn reference_root(reference: &str) -> &str {
    reference
        .trim_start_matches('@')
        .split('.')
        .next()
        .unwrap_or_default()
}

fn validate_result_consumption(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
) -> Result<(), Error> {
    let sources = body
        .parameters
        .iter()
        .zip(&body.parameter_types)
        .filter(|(_, ty)| ty.starts_with("Result<"))
        .map(|(name, _)| (name.as_str(), false, body.line))
        .chain(
            body.nodes
                .iter()
                .filter(|node| node.result_type.starts_with("Result<"))
                .map(|node| (node.id.as_str(), true, node.line)),
        );
    for (source, is_node, line) in sources {
        let mut pending = vec![(source, is_node)];
        let mut seen = HashSet::new();
        let mut consumed = false;
        while let Some((id, node_source)) = pending.pop() {
            if !seen.insert((id, node_source)) {
                continue;
            }
            let matches_source = |reference: &str| {
                reference.starts_with('@') == node_source && reference_root(reference) == id
            };
            if body
                .return_references
                .iter()
                .any(|reference| matches_source(reference))
            {
                consumed = true;
                break;
            }
            for node in &body.nodes {
                if !node
                    .arguments
                    .iter()
                    .any(|reference| matches_source(reference))
                {
                    continue;
                }
                let selected_callback_consumes = node.callee == "core::choose"
                    && node
                        .argument_values
                        .get(1)
                        .is_some_and(|value| matches_source(value));
                if node.callee == "core::case_result"
                    || selected_callback_consumes
                    || find_callback(modules, module, &node.callee).is_some()
                {
                    consumed = true;
                    break;
                }
                pending.push((&node.id, true));
            }
            if consumed {
                break;
            }
        }
        if !consumed {
            return Err(Error::Semantic(format!(
                "{}:{}: unconsumed Result {}{} in {}: a completion edge does not consume an error",
                module.path.display(),
                line,
                if is_node { "@" } else { "" },
                source,
                body.function
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct CallCycleEdge {
    target: String,
    location: DiagnosticLocation,
    node_id: Option<String>,
}

struct CallCycleContext<'a> {
    modules: &'a BTreeMap<String, Module>,
    module: &'a Module,
    caller: &'a str,
}

fn call_cycle_edge(
    context: &CallCycleContext<'_>,
    callee: &str,
    node: &GraphNode,
) -> Option<CallCycleEdge> {
    let target = if callee.contains("::") {
        callee.to_owned()
    } else {
        format!("{}::{callee}", context.module.name)
    };
    let (path, name) = target.rsplit_once("::")?;
    let is_function = context.modules.get(path).is_some_and(|target_module| {
        target_module
            .bodies
            .iter()
            .any(|body| body.function == name)
    });
    is_function.then(|| CallCycleEdge {
        target,
        location: DiagnosticLocation {
            path: context.module.path.clone(),
            span: node.source_span.clone(),
        },
        node_id: Some(node.id.clone()),
    })
}

fn add_call_cycle_edge(
    calls: &mut BTreeMap<String, Vec<CallCycleEdge>>,
    context: &CallCycleContext<'_>,
    callee: &str,
    node: &GraphNode,
) {
    let Some(edge) = call_cycle_edge(context, callee, node) else {
        return;
    };
    let edges = calls.entry(context.caller.to_owned()).or_default();
    if !edges.iter().any(|existing| {
        existing.target == edge.target
            && existing.location == edge.location
            && existing.node_id == edge.node_id
    }) {
        edges.push(edge);
    }
}

fn collect_call_cycle_edges(
    calls: &mut BTreeMap<String, Vec<CallCycleEdge>>,
    context: &CallCycleContext<'_>,
    node: &GraphNode,
) {
    add_call_cycle_edge(calls, context, &node.callee, node);
    for callback in &node.callbacks {
        add_call_cycle_edge(calls, context, callback, node);
    }
    for nested in node
        .argument_calls
        .iter()
        .flatten()
        .chain(&node.nested_calls)
    {
        collect_call_cycle_edges(calls, context, nested);
    }
}

fn call_cycle_graph(modules: &BTreeMap<String, Module>) -> BTreeMap<String, Vec<CallCycleEdge>> {
    let mut calls = BTreeMap::<String, Vec<CallCycleEdge>>::new();
    for module in modules.values() {
        for body in &module.bodies {
            let caller = format!("{}::{}", module.name, body.function);
            let context = CallCycleContext {
                modules,
                module,
                caller: &caller,
            };
            for node in body
                .nodes
                .iter()
                .chain(body.return_call.iter())
                .chain(&body.return_calls)
            {
                collect_call_cycle_edges(&mut calls, &context, node);
            }
        }
    }
    calls
}

fn find_call_cycle(
    start: &str,
    calls: &BTreeMap<String, Vec<CallCycleEdge>>,
) -> Option<(Vec<String>, CallCycleEdge, Option<CallCycleEdge>)> {
    let mut pending = vec![(vec![start.to_owned()], Vec::<CallCycleEdge>::new())];
    let mut seen = HashSet::new();
    while let Some((path, path_edges)) = pending.pop() {
        let last = path.last().expect("nonempty call path");
        if !seen.insert(last.clone()) {
            continue;
        }
        for edge in calls.get(last).into_iter().flatten() {
            if edge.target == start {
                let mut cycle = path.clone();
                cycle.push(start.to_owned());
                let primary = path_edges.first().cloned().unwrap_or_else(|| edge.clone());
                let related = (!path_edges.is_empty()).then(|| edge.clone());
                return Some((cycle, primary, related));
            }
            let mut extended_path = path.clone();
            extended_path.push(edge.target.clone());
            let mut extended_edges = path_edges.clone();
            extended_edges.push(edge.clone());
            pending.push((extended_path, extended_edges));
        }
    }
    None
}

fn call_cycle_diagnostic(
    start: &str,
    cycle: &[String],
    primary: CallCycleEdge,
    related: Option<CallCycleEdge>,
) -> Diagnostic {
    Diagnostic {
        reason_code: "AL3003".into(),
        message: format!("recursive call cycle: {}", cycle.join(" -> ")),
        primary: primary.location,
        symbol_path: Some(start.to_owned()),
        node_id: primary.node_id,
        related: related.map(|edge| vec![edge.location]).unwrap_or_default(),
    }
}

fn validate_call_cycles(modules: &BTreeMap<String, Module>) -> Result<(), Error> {
    let calls = call_cycle_graph(modules);
    for start in calls.keys() {
        if let Some((cycle, primary, related)) = find_call_cycle(start, &calls) {
            return Err(Error::Diagnostic(Box::new(call_cycle_diagnostic(
                start, &cycle, primary, related,
            ))));
        }
    }
    Ok(())
}

fn record_type_location(modules: &BTreeMap<String, Module>, symbol: &str) -> DiagnosticLocation {
    let (module_name, type_name) = symbol.rsplit_once("::").expect("qualified record name");
    let module = modules.get(module_name).expect("record module exists");
    DiagnosticLocation {
        path: module.path.clone(),
        span: module
            .type_spans
            .get(type_name)
            .expect("record declaration span exists")
            .clone(),
    }
}

fn is_relational_operator(callee: &str) -> bool {
    matches!(
        callee.strip_prefix("rel::"),
        Some(
            "scan"
                | "filter"
                | "project"
                | "join"
                | "group"
                | "aggregate"
                | "distinct"
                | "order_by"
                | "limit"
                | "collect"
                | "insert"
                | "update"
                | "delete"
        )
    )
}

fn relational_operation(node: &GraphNode) -> Option<&GraphNode> {
    if is_relational_operator(&node.callee) {
        return Some(node);
    }
    node.nested_calls
        .iter()
        .chain(node.argument_calls.iter().flatten())
        .find_map(relational_operation)
}

fn body_relational_operation(body: &FunctionBody) -> Option<&GraphNode> {
    body.nodes
        .iter()
        .find_map(relational_operation)
        .or_else(|| body.return_call.as_ref().and_then(relational_operation))
        .or_else(|| body.return_calls.iter().find_map(relational_operation))
}

fn body_execution_domain(module: &Module, body: &FunctionBody) -> ExecutionDomain {
    body.domain.unwrap_or_else(|| {
        if module.language == "0.2" && body_relational_operation(body).is_some() {
            ExecutionDomain::Relational
        } else {
            ExecutionDomain::Compute
        }
    })
}

fn validate_domain_placement(module: &Module, body: &FunctionBody) -> Result<(), Error> {
    if body.domain != Some(ExecutionDomain::Compute) {
        return Ok(());
    }
    let Some(operation) = body_relational_operation(body) else {
        return Ok(());
    };
    Err(Error::Diagnostic(Box::new(Diagnostic {
        reason_code: "AL4001".into(),
        message: format!(
            "relational operation {} requires the relational execution domain",
            operation.callee
        ),
        primary: DiagnosticLocation {
            path: module.path.clone(),
            span: operation.source_span.clone(),
        },
        symbol_path: Some(format!("{}::{}", module.name, body.function)),
        node_id: Some(operation.id.clone()),
        related: Vec::new(),
    })))
}

fn validate_record_type_cycles(modules: &BTreeMap<String, Module>) -> Result<(), Error> {
    let mut graph = BTreeMap::<String, BTreeSet<String>>::new();
    for module in modules.values() {
        for (record_name, fields) in &module.records {
            let source = format!("{}::{record_name}", module.name);
            let dependencies = graph.entry(source).or_default();
            for (_, field_type) in fields {
                for item in field_type.split(['<', ',', '>']) {
                    let item = item.trim();
                    if item.is_empty() || matches!(item, "List" | "Result") {
                        continue;
                    }
                    let target = canonical_type(modules, &module.name, item);
                    if let Some((target_module, target_name)) = target.rsplit_once("::")
                        && modules
                            .get(target_module)
                            .is_some_and(|source| source.records.contains_key(target_name))
                    {
                        dependencies.insert(target);
                    }
                }
            }
        }
    }
    let mut states = BTreeMap::<String, u8>::new();
    let mut stack = Vec::new();
    for record in graph.keys() {
        if let Some(cycle) = find_graph_cycle(record, &graph, &mut states, &mut stack) {
            let first = cycle.first().expect("type cycle is nonempty");
            let related = cycle
                .get(1)
                .filter(|second| *second != first)
                .map(|second| vec![record_type_location(modules, second)])
                .unwrap_or_default();
            return Err(Error::Diagnostic(Box::new(Diagnostic {
                reason_code: "AL3004".into(),
                message: format!("recursive type cycle: {}", cycle.join(" -> ")),
                primary: record_type_location(modules, first),
                symbol_path: Some(first.clone()),
                node_id: None,
                related,
            })));
        }
    }
    Ok(())
}

fn find_graph_cycle(
    current: &str,
    graph: &BTreeMap<String, BTreeSet<String>>,
    states: &mut BTreeMap<String, u8>,
    stack: &mut Vec<String>,
) -> Option<Vec<String>> {
    states.insert(current.to_owned(), 1);
    stack.push(current.to_owned());
    for next in graph.get(current).into_iter().flatten() {
        match states.get(next).copied().unwrap_or(0) {
            0 => {
                if let Some(cycle) = find_graph_cycle(next, graph, states, stack) {
                    return Some(cycle);
                }
            }
            1 => {
                let start = stack.iter().position(|item| item == next)?;
                let mut cycle = stack[start..].to_vec();
                cycle.push(next.clone());
                return Some(cycle);
            }
            _ => {}
        }
    }
    stack.pop();
    states.insert(current.to_owned(), 2);
    None
}

struct NodeDiagnosticContext<'a> {
    modules: &'a BTreeMap<String, Module>,
    module: &'a Module,
    body: &'a FunctionBody,
    node: &'a GraphNode,
}

fn node_validation_error(error: Error, context: NodeDiagnosticContext<'_>) -> Error {
    let message = match error {
        Error::Semantic(message) => message,
        other => return other,
    };
    let related_target = if context.node.callee.starts_with("core::") {
        context.node.callbacks.first()
    } else {
        Some(&context.node.callee)
    };
    let related = related_target
        .and_then(|callee| {
            let (module_name, function_name) = callee
                .split_once("::")
                .unwrap_or((&context.module.name, callee));
            context.modules.get(module_name).and_then(|target| {
                target
                    .functions
                    .iter()
                    .chain(&target.external)
                    .find(|signature| signature.name == function_name)
                    .map(|signature| DiagnosticLocation {
                        path: target.path.clone(),
                        span: signature.source_span.clone(),
                    })
            })
        })
        .into_iter()
        .collect();
    Error::Diagnostic(Box::new(Diagnostic {
        reason_code: "AL3001".into(),
        message,
        primary: DiagnosticLocation {
            path: context.module.path.clone(),
            span: context.node.source_span.clone(),
        },
        symbol_path: Some(format!(
            "{}::{}",
            context.module.name, context.body.function
        )),
        node_id: Some(context.node.id.clone()),
        related,
    }))
}

fn node_dependency_graph(
    outgoing: &BTreeMap<String, Vec<String>>,
    candidates: &BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    candidates
        .iter()
        .map(|node| {
            (
                node.clone(),
                outgoing
                    .get(node)
                    .into_iter()
                    .flatten()
                    .filter(|dependency| candidates.contains(*dependency))
                    .cloned()
                    .collect::<BTreeSet<_>>(),
            )
        })
        .collect()
}

fn find_node_dependency_cycle(
    outgoing: &BTreeMap<String, Vec<String>>,
    candidates: &BTreeSet<String>,
) -> Option<Vec<String>> {
    let graph = node_dependency_graph(outgoing, candidates);
    let mut states = BTreeMap::new();
    let mut stack = Vec::new();
    for node in graph.keys() {
        if states.get(node).copied().unwrap_or(0) == 0
            && let Some(cycle) = find_graph_cycle(node, &graph, &mut states, &mut stack)
        {
            return Some(cycle);
        }
    }
    None
}

fn node_location(module: &Module, body: &FunctionBody, node_id: &str) -> DiagnosticLocation {
    let node = body
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .expect("cycle node belongs to the function");
    DiagnosticLocation {
        path: module.path.clone(),
        span: node.source_span.clone(),
    }
}

fn node_dependency_diagnostic(
    module: &Module,
    body: &FunctionBody,
    cycle: &[String],
) -> Diagnostic {
    let first = cycle.first().expect("node cycle is nonempty");
    let related = cycle
        .get(1)
        .filter(|second| *second != first)
        .map(|second| vec![node_location(module, body, second)])
        .unwrap_or_default();
    Diagnostic {
        reason_code: "AL3007".into(),
        message: dependency_cycle_message(&body.function, cycle),
        primary: node_location(module, body, first),
        symbol_path: Some(format!("{}::{}", module.name, body.function)),
        node_id: Some(first.clone()),
        related,
    }
}

fn dependency_cycle_message(function: &str, cycle: &[String]) -> String {
    let path = cycle
        .iter()
        .map(|node_id| format!("@{node_id}"))
        .collect::<Vec<_>>()
        .join(" -> ");
    format!("value or completion dependency cycle in {function}: {path}")
}

fn validate_semantics(modules: &BTreeMap<String, Module>) -> Result<(), Error> {
    validate_semantics_scoped(modules, None)
}

fn validate_semantics_scoped(
    modules: &BTreeMap<String, Module>,
    selected: Option<&BTreeSet<DeclarationAddress>>,
) -> Result<(), Error> {
    validate_record_type_cycles(modules)?;
    const BUILTIN_TYPES: &[&str] = &[
        "Unit", "Bool", "Nat", "U64", "Text", "Bytes", "List", "Result",
    ];
    for module in modules.values() {
        let mut names = HashSet::new();
        for type_name in &module.declared_types {
            if !names.insert(type_name.clone()) {
                return Err(Error::Semantic(format!(
                    "duplicate declaration {type_name:?} in module {:?}",
                    module.name
                )));
            }
        }
        for signature in module.functions.iter().chain(&module.external) {
            if !names.insert(signature.name.clone()) {
                return Err(Error::Semantic(format!(
                    "duplicate declaration {:?} in module {:?}",
                    signature.name, module.name
                )));
            }
            if signature.args.iter().collect::<HashSet<_>>().len() != signature.args.len() {
                return Err(Error::Semantic(format!(
                    "duplicate parameter in {:?}",
                    signature.name
                )));
            }
        }
        for body in &module.bodies {
            if !body_selected(selected, module, body) {
                continue;
            }
            validate_domain_placement(module, body)?;
            let mut ids = HashSet::new();
            for node in &body.nodes {
                if !ids.insert(node.id.clone()) {
                    return Err(Error::Semantic(format!(
                        "{}:{}: duplicate node label @{} in {:?}",
                        module.path.display(),
                        node.line,
                        node.id,
                        body.function
                    )));
                }
            }
            let mut indegree = body
                .nodes
                .iter()
                .map(|node| (node.id.clone(), 0usize))
                .collect::<BTreeMap<_, _>>();
            for call in body_call_nodes(body) {
                check_callee_effects(modules, module, body, &call.callee, call)?;
                for callback in &call.callbacks {
                    check_callee_effects(modules, module, body, callback, call)?;
                }
            }
            for node in &body.nodes {
                let validation: Result<(), Error> = (|| {
                    for reference in &node.arguments {
                        validate_value_reference(module, body, &ids, reference, node.line)?;
                        projected_value_type(modules, module, body, reference)?;
                    }
                    if !node.callee.starts_with("core::") {
                        validate_enum_constructor(modules, module, body, node)?;
                        validate_record_constructor(modules, module, body, node)?;
                        validate_direct_call(modules, module, body, node)?;
                    }
                    if node.callee == "core::eq" {
                        validate_equality_node(modules, module, body, node)?;
                    }
                    if matches!(node.callee.as_str(), "core::filter" | "core::map") {
                        validate_list_callback_node(modules, module, body, node)?;
                    }
                    if matches!(
                        node.callee.as_str(),
                        "core::lt" | "core::le" | "core::gt" | "core::ge"
                    ) {
                        validate_numeric_node(modules, module, body, node, true)?;
                    }
                    if matches!(
                        node.callee.as_str(),
                        "core::add" | "core::sub" | "core::mul" | "core::rem"
                    ) {
                        validate_numeric_node(modules, module, body, node, false)?;
                    }
                    if matches!(
                        node.callee.as_str(),
                        "core::checked_add" | "core::checked_sub" | "core::checked_mul"
                    ) {
                        validate_checked_arithmetic(modules, module, body, node)?;
                    }
                    if node.callee == "core::iterate_while" {
                        validate_iterate_while_node(modules, module, body, node)?;
                    }
                    if matches!(node.callee.as_str(), "core::ok" | "core::err") {
                        validate_result_injection(modules, module, body, node)?;
                    }
                    if node.callee == "core::case_result" {
                        validate_case_result_node(modules, module, body, node)?;
                    }
                    if node.callee == "core::choose" {
                        validate_choose_node(modules, module, body, node)?;
                    }
                    if node.callee == "core::fold" {
                        validate_fold_node(modules, module, body, node)?;
                    }
                    if node.callee == "core::len" {
                        validate_len_node(modules, module, body, node)?;
                    }
                    if matches!(
                        node.callee.as_str(),
                        "core::not" | "core::and" | "core::or" | "core::implies"
                    ) {
                        validate_boolean_node(modules, module, body, node)?;
                    }
                    Ok(())
                })();
                validation.map_err(|error| {
                    node_validation_error(
                        error,
                        NodeDiagnosticContext {
                            modules,
                            module,
                            body,
                            node,
                        },
                    )
                })?;
            }
            for reference in &body.return_references {
                validate_value_reference(module, body, &ids, reference, body.line)?;
                projected_value_type(modules, module, body, reference)?;
            }
            let signature = module
                .functions
                .iter()
                .find(|signature| signature.name == body.function)
                .expect("function body was parsed from a signature");
            let return_type = if body
                .return_references
                .iter()
                .any(|reference| reference == &body.return_expression)
            {
                projected_value_type(modules, module, body, &body.return_expression)?
            } else if let Some(expression) = &body.return_call {
                infer_return_expression_type(
                    ReturnExpressionContext {
                        modules,
                        module,
                        body,
                        expected: &signature.returns,
                    },
                    expression,
                )?
            } else if !body.return_calls.is_empty() {
                let root_callee = body
                    .return_expression
                    .trim_matches(['(', ')'])
                    .split('(')
                    .next()
                    .unwrap_or_default();
                let mut inferred = None;
                for expression in &body.return_calls {
                    let expression_type = if expression.callee == root_callee {
                        infer_return_expression_type(
                            ReturnExpressionContext {
                                modules,
                                module,
                                body,
                                expected: &signature.returns,
                            },
                            expression,
                        )?
                    } else {
                        infer_expression_type(modules, module, body, expression)?
                    };
                    if let Some(expression_type) = expression_type
                        && expression.callee == root_callee
                    {
                        inferred = Some(expression_type);
                    }
                }
                inferred
            } else {
                simple_value_type(body, &body.return_expression)
            };
            if let Some(actual) = return_type
                && canonical_type(modules, &module.name, &actual)
                    != canonical_type(modules, &module.name, &signature.returns)
            {
                return Err(Error::Diagnostic(Box::new(Diagnostic {
                    reason_code: "AL3002".into(),
                    message: format!(
                        "return type mismatch in {}: expected {}, found {}",
                        body.function, signature.returns, actual
                    ),
                    primary: DiagnosticLocation {
                        path: module.path.clone(),
                        span: body.return_source_span.clone(),
                    },
                    symbol_path: Some(format!("{}::{}", module.name, body.function)),
                    node_id: None,
                    related: vec![DiagnosticLocation {
                        path: module.path.clone(),
                        span: signature.source_span.clone(),
                    }],
                })));
            }

            let mut outgoing = BTreeMap::<String, Vec<String>>::new();
            for node in &body.nodes {
                let mut dependencies = node.after.clone();
                for reference in &node.arguments {
                    if let Some(label) = reference.strip_prefix('@') {
                        let label = label.split('.').next().unwrap_or_default().to_owned();
                        if !dependencies.contains(&label) {
                            dependencies.push(label);
                        }
                    }
                }
                for dependency in dependencies {
                    if !ids.contains(&dependency) {
                        return Err(Error::Semantic(format!(
                            "{}:{}: unknown completion dependency @{} in {:?}",
                            module.path.display(),
                            node.line,
                            dependency,
                            body.function
                        )));
                    }
                    *indegree
                        .get_mut(&node.id)
                        .expect("node ID was just indexed") += 1;
                    outgoing
                        .entry(dependency)
                        .or_default()
                        .push(node.id.clone());
                }
            }
            let mut ready = indegree
                .iter()
                .filter(|(_, degree)| **degree == 0)
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            let mut visited = 0usize;
            while let Some(id) = ready.pop() {
                visited += 1;
                for dependent in outgoing.get(&id).into_iter().flatten() {
                    let degree = indegree
                        .get_mut(dependent)
                        .expect("dependent node was indexed");
                    *degree -= 1;
                    if *degree == 0 {
                        ready.push(dependent.clone());
                    }
                }
            }
            if visited != body.nodes.len() {
                let cyclic_nodes = indegree
                    .iter()
                    .filter(|(_, degree)| **degree > 0)
                    .map(|(node_id, _)| node_id.clone())
                    .collect::<BTreeSet<_>>();
                let cycle = find_node_dependency_cycle(&outgoing, &cyclic_nodes)
                    .expect("remaining dependency nodes contain a cycle");
                return Err(Error::Diagnostic(Box::new(node_dependency_diagnostic(
                    module, body, &cycle,
                ))));
            }
            validate_effect_order(modules, module, body, &outgoing)?;
            validate_result_consumption(modules, module, body)?;
        }
        for reference in &module.references {
            if BUILTIN_TYPES.contains(&reference.path.as_str()) {
                continue;
            }
            if reference.path.starts_with("core::") {
                const CORE_OPERATIONS: &[&str] = &[
                    "core::ok",
                    "core::err",
                    "core::eq",
                    "core::lt",
                    "core::le",
                    "core::gt",
                    "core::ge",
                    "core::not",
                    "core::and",
                    "core::or",
                    "core::implies",
                    "core::add",
                    "core::sub",
                    "core::mul",
                    "core::rem",
                    "core::checked_add",
                    "core::checked_sub",
                    "core::checked_mul",
                    "core::len",
                    "core::map",
                    "core::filter",
                    "core::fold",
                    "core::choose",
                    "core::case_result",
                    "core::iterate_while",
                ];
                if !CORE_OPERATIONS.contains(&reference.path.as_str()) {
                    return Err(Error::Semantic(format!(
                        "{}:{}: unsupported core operation {}",
                        module.path.display(),
                        reference.line,
                        reference.path
                    )));
                }
                continue;
            }
            let resolved = if let Some((origin, name)) = enum_path(modules, module, &reference.path)
            {
                let tag = reference
                    .path
                    .rsplit_once("::")
                    .expect("enum path was resolved")
                    .1;
                modules[origin].enums[name].contains(tag)
            } else if let Some((target_module, symbol)) = reference.path.rsplit_once("::") {
                modules.get(target_module).is_some_and(|target| {
                    target.declared_types.iter().any(|name| name == symbol)
                        || target.functions.iter().any(|item| item.name == symbol)
                        || target.external.iter().any(|item| item.name == symbol)
                })
            } else {
                module
                    .declared_types
                    .iter()
                    .any(|name| name == &reference.path)
                    || module
                        .functions
                        .iter()
                        .any(|item| item.name == reference.path)
                    || module
                        .external
                        .iter()
                        .any(|item| item.name == reference.path)
            };
            if !resolved {
                return Err(Error::Diagnostic(Box::new(Diagnostic {
                    reason_code: "AL2001".into(),
                    message: format!(
                        "unresolved reference {:?} in module {:?}",
                        reference.path, module.name
                    ),
                    primary: DiagnosticLocation {
                        path: module.path.clone(),
                        span: reference.source_span.clone(),
                    },
                    symbol_path: Some(reference.path.clone()),
                    node_id: None,
                    related: Vec::new(),
                })));
            }
        }
    }
    validate_contracts(modules)?;
    validate_call_cycles(modules)?;
    validate_cross_domain_boundaries(modules)?;
    Ok(())
}

fn body_selected(
    selected: Option<&BTreeSet<DeclarationAddress>>,
    module: &Module,
    body: &FunctionBody,
) -> bool {
    selected.is_none_or(|declarations| {
        declarations.contains(&DeclarationAddress::Function(FunctionAddress {
            module_path: module.name.clone(),
            function: body.function.clone(),
        }))
    })
}

fn type_contains_constructor(type_name: &str, constructors: &[&str]) -> bool {
    let type_name = type_name.trim();
    let (head, arguments) = type_name
        .split_once('<')
        .map(|(head, arguments)| (head.trim(), Some(arguments.trim_end_matches('>').trim())))
        .unwrap_or((type_name, None));
    let constructor = head.rsplit("::").next().unwrap_or(head);
    constructors.contains(&constructor)
        || arguments.is_some_and(|arguments| {
            let mut depth = 0usize;
            let mut start = 0usize;
            for (index, character) in arguments.char_indices() {
                match character {
                    '<' => depth += 1,
                    '>' => depth = depth.saturating_sub(1),
                    ',' if depth == 0 => {
                        if type_contains_constructor(&arguments[start..index], constructors) {
                            return true;
                        }
                        start = index + 1;
                    }
                    _ => {}
                }
            }
            type_contains_constructor(&arguments[start..], constructors)
        })
}

fn returned_call(body: &FunctionBody) -> Option<&GraphNode> {
    if let Some(call) = &body.return_call {
        return Some(call);
    }
    let expression = body.return_expression.trim().trim_matches(['(', ')']);
    let reference = expression.strip_prefix('@')?;
    let node_id = reference.split('.').next()?;
    body.nodes.iter().find(|node| node.id == node_id)
}

fn returned_collect<'a>(
    modules: &'a BTreeMap<String, Module>,
    module: &'a Module,
    body: &'a FunctionBody,
    visiting: &mut BTreeSet<String>,
) -> Option<(&'a Module, &'a FunctionBody, &'a GraphNode)> {
    let call = returned_call(body)?;
    collect_in_expression(modules, module, body, call, visiting)
}

fn collect_in_expression<'a>(
    modules: &'a BTreeMap<String, Module>,
    module: &'a Module,
    body: &'a FunctionBody,
    expression: &'a GraphNode,
    visiting: &mut BTreeSet<String>,
) -> Option<(&'a Module, &'a FunctionBody, &'a GraphNode)> {
    if expression.callee == "rel::collect" {
        return Some((module, body, expression));
    }
    let qualified = qualify_callee(&module.name, &expression.callee);
    if visiting.insert(qualified)
        && let Some((target_module, _, target_body)) =
            function_body_for(modules, module, &expression.callee)
        && let Some(materialization) =
            returned_collect(modules, target_module, target_body, visiting)
    {
        return Some(materialization);
    }
    expression
        .argument_calls
        .iter()
        .flatten()
        .find_map(|nested| collect_in_expression(modules, module, body, nested, visiting))
}

fn function_body_for<'a>(
    modules: &'a BTreeMap<String, Module>,
    current_module: &Module,
    callee: &str,
) -> Option<(&'a Module, &'a Signature, &'a FunctionBody)> {
    let qualified = qualify_callee(&current_module.name, callee);
    let (module_name, function_name) = qualified.rsplit_once("::")?;
    let module = modules.get(module_name)?;
    let signature = module
        .functions
        .iter()
        .find(|signature| signature.name == function_name)?;
    let body = module
        .bodies
        .iter()
        .find(|body| body.function == function_name)?;
    Some((module, signature, body))
}

fn external_signature_for<'a>(
    modules: &'a BTreeMap<String, Module>,
    current_module: &Module,
    callee: &str,
) -> Option<(&'a Module, &'a Signature)> {
    let qualified = qualify_callee(&current_module.name, callee);
    let (module_name, function_name) = qualified.rsplit_once("::")?;
    let module = modules.get(module_name)?;
    let signature = module
        .external
        .iter()
        .find(|signature| signature.name == function_name)?;
    Some((module, signature))
}

fn append_graph_nodes<'a>(
    node: &'a GraphNode,
    seen: &mut HashSet<(String, usize)>,
    calls: &mut Vec<&'a GraphNode>,
) {
    if !seen.insert((node.id.clone(), node.source_span.byte_start)) {
        return;
    }
    calls.push(node);
    for child in node
        .argument_calls
        .iter()
        .flatten()
        .chain(&node.nested_calls)
    {
        append_graph_nodes(child, seen, calls);
    }
}

fn body_call_nodes(body: &FunctionBody) -> Vec<&GraphNode> {
    let mut seen = HashSet::new();
    let mut calls = Vec::new();
    for node in &body.nodes {
        append_graph_nodes(node, &mut seen, &mut calls);
    }
    if let Some(call) = &body.return_call {
        append_graph_nodes(call, &mut seen, &mut calls);
    }
    for call in &body.return_calls {
        append_graph_nodes(call, &mut seen, &mut calls);
    }
    calls
}

fn boolean_field_projection(expression: &str) -> Option<&str> {
    let mut parts = expression.split('.');
    let parameter = parts.next()?;
    let fields = parts.collect::<Vec<_>>();
    (!parameter.is_empty() && !fields.is_empty() && fields.iter().all(|field| !field.is_empty()))
        .then_some(parameter)
}

fn is_relational_boolean_projection(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    expression: &str,
) -> bool {
    let expression = unparenthesized(expression);
    if expression == "true" || expression == "false" {
        return true;
    }
    if expression == body.parameters[0] {
        return canonical_type(modules, &module.name, &body.parameter_types[0]) == "Bool";
    }
    let Some(parameter) = boolean_field_projection(expression) else {
        return false;
    };
    parameter == body.parameters[0]
        && projected_value_type(modules, module, body, expression)
            .ok()
            .flatten()
            .is_some_and(|ty| canonical_type(modules, &module.name, &ty) == "Bool")
}

fn is_relational_boolean_expression(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    expression: &GraphNode,
) -> bool {
    let arity = match expression.callee.as_str() {
        "core::not" => 1,
        "core::and" | "core::or" | "core::implies" => 2,
        _ => return false,
    };
    expression.result_type == "Bool"
        && expression.argument_count == arity
        && expression.argument_values.len() == arity
        && expression.argument_calls.len() == arity
        && expression.callbacks.is_empty()
        && expression
            .argument_values
            .iter()
            .zip(&expression.argument_calls)
            .all(|(value, nested)| {
                nested.as_ref().map_or_else(
                    || is_relational_boolean_projection(modules, module, body, value),
                    |nested| is_relational_boolean_expression(modules, module, body, nested),
                )
            })
}

fn is_relationally_specializable_boolean_projection(
    modules: &BTreeMap<String, Module>,
    caller_module: &Module,
    target_module: &Module,
    signature: &Signature,
    body: &FunctionBody,
) -> bool {
    if caller_module.language != "0.2"
        || target_module.language != "0.2"
        || body.domain.is_some()
        || !signature.pure
        || !signature.effects.is_empty()
        || canonical_type(modules, &target_module.name, &signature.returns) != "Bool"
        || !body.nodes.is_empty()
        || target_module
            .contracts
            .iter()
            .any(|contract| contract.owner == signature.name)
        || body.parameters.len() != 1
        || body.parameter_types.len() != 1
    {
        return false;
    }
    if let Some(expression) = &body.return_call {
        is_relational_boolean_expression(modules, target_module, body, expression)
    } else {
        is_relational_boolean_projection(modules, target_module, body, &body.return_expression)
    }
}

fn scalar_transfer_return_supported(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    return_type: &str,
) -> bool {
    generic_type_arguments(return_type, "Result")
        .filter(|parts| parts.len() == 2)
        .is_some_and(|parts| canonical_type(modules, &module.name, parts[0]) == "U64")
}

fn validate_scalar_transfer_call(
    modules: &BTreeMap<String, Module>,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
    caller_domain: ExecutionDomain,
) -> Result<(), Error> {
    if module.language != "0.2" {
        return Err(Error::Diagnostic(Box::new(Diagnostic {
            reason_code: "AL4002".into(),
            message: "transfer scalar is available only in AgentLang 0.2".into(),
            primary: DiagnosticLocation {
                path: module.path.clone(),
                span: node.source_span.clone(),
            },
            symbol_path: Some(format!("{}::{}", module.name, body.function)),
            node_id: Some(node.id.clone()),
            related: Vec::new(),
        })));
    }
    let target = function_body_for(modules, module, &node.callee);
    let valid = caller_domain == ExecutionDomain::Compute
        && node.callbacks.is_empty()
        && target
            .as_ref()
            .is_some_and(|(target_module, signature, target_body)| {
                body_execution_domain(target_module, target_body) == ExecutionDomain::Relational
                    && scalar_transfer_return_supported(modules, target_module, &signature.returns)
            });
    if valid {
        return Ok(());
    }

    let related = target
        .as_ref()
        .map(|(target_module, _, target_body)| DiagnosticLocation {
            path: target_module.path.clone(),
            span: target_body.source_span.clone(),
        })
        .into_iter()
        .collect();
    Err(Error::Diagnostic(Box::new(Diagnostic {
        reason_code: "AL4002".into(),
        message: "scalar transfer requires a compute-to-relational call returning Result<U64, E> with no callback arguments".into(),
        primary: DiagnosticLocation {
            path: module.path.clone(),
            span: node.source_span.clone(),
        },
        symbol_path: Some(format!("{}::{}", module.name, body.function)),
        node_id: Some(node.id.clone()),
        related,
    })))
}

fn validate_cross_domain_boundaries(modules: &BTreeMap<String, Module>) -> Result<(), Error> {
    for module in modules.values() {
        for body in &module.bodies {
            let caller_domain = body_execution_domain(module, body);
            for node in body_call_nodes(body) {
                if node.scalar_transfer {
                    validate_scalar_transfer_call(modules, module, body, node, caller_domain)?;
                }
                for callee in std::iter::once(&node.callee).chain(node.callbacks.iter()) {
                    let Some((target_module, signature, target_body)) =
                        function_body_for(modules, module, callee)
                    else {
                        if caller_domain == ExecutionDomain::Relational
                            && !is_relational_operator(callee)
                            && let Some((target_module, signature)) =
                                external_signature_for(modules, module, callee)
                        {
                            return Err(Error::Diagnostic(Box::new(Diagnostic {
                                reason_code: "AL4003".into(),
                                message: format!(
                                    "external function {}::{} has no supported relational specialization; explicit cross-domain bridges are required",
                                    target_module.name, signature.name
                                ),
                                primary: DiagnosticLocation {
                                    path: module.path.clone(),
                                    span: node.source_span.clone(),
                                },
                                symbol_path: Some(format!("{}::{}", module.name, body.function)),
                                node_id: Some(node.id.clone()),
                                related: vec![DiagnosticLocation {
                                    path: target_module.path.clone(),
                                    span: signature.source_span.clone(),
                                }],
                            })));
                        }
                        continue;
                    };
                    let target_domain = body_execution_domain(target_module, target_body);
                    if caller_domain == ExecutionDomain::Relational
                        && target_domain == ExecutionDomain::Compute
                        && !is_relationally_specializable_boolean_projection(
                            modules,
                            module,
                            target_module,
                            signature,
                            target_body,
                        )
                    {
                        return Err(Error::Diagnostic(Box::new(Diagnostic {
                            reason_code: "AL4003".into(),
                            message: format!(
                                "compute function {}::{} has no supported relational specialization; explicit cross-domain bridges are required",
                                target_module.name, target_body.function
                            ),
                            primary: DiagnosticLocation {
                                path: module.path.clone(),
                                span: node.source_span.clone(),
                            },
                            symbol_path: Some(format!("{}::{}", module.name, body.function)),
                            node_id: Some(node.id.clone()),
                            related: vec![DiagnosticLocation {
                                path: target_module.path.clone(),
                                span: target_body.source_span.clone(),
                            }],
                        })));
                    }
                    if caller_domain != ExecutionDomain::Compute
                        || target_domain != ExecutionDomain::Relational
                    {
                        continue;
                    }
                    let returned_relation = type_contains_constructor(
                        &signature.returns,
                        &["Relation", "OrderedRelation"],
                    );
                    let returned_list = type_contains_constructor(&signature.returns, &["List"]);
                    let collected =
                        returned_collect(modules, target_module, target_body, &mut BTreeSet::new())
                            .is_some();
                    let reason = if returned_relation {
                        Some(
                            "a relational plan cannot cross into compute; materialize it with rel::collect",
                        )
                    } else if returned_list && !collected {
                        Some(
                            "a list returned from a relational region requires explicit rel::collect materialization",
                        )
                    } else if !returned_list && !node.scalar_transfer {
                        Some(
                            "a scalar result from a relational region requires an explicit bridge declaration",
                        )
                    } else {
                        None
                    };
                    if let Some(reason) = reason {
                        return Err(Error::Diagnostic(Box::new(Diagnostic {
                            reason_code: "AL4002".into(),
                            message: format!(
                                "{reason} at {}::{}",
                                target_module.name, target_body.function
                            ),
                            primary: DiagnosticLocation {
                                path: module.path.clone(),
                                span: node.source_span.clone(),
                            },
                            symbol_path: Some(format!("{}::{}", module.name, body.function)),
                            node_id: Some(node.id.clone()),
                            related: vec![DiagnosticLocation {
                                path: target_module.path.clone(),
                                span: target_body.source_span.clone(),
                            }],
                        })));
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn project_snapshot(project: &Project) -> Result<ProjectSnapshot, Error> {
    let mut snapshot = ProjectSnapshot {
        language: project.language.clone(),
        entry: project.entry.clone(),
        revision: snapshot_revision(project),
        module_revisions: project
            .modules
            .iter()
            .map(|(name, module)| (name.clone(), semantic_revision(module)))
            .collect(),
        module_index: BTreeMap::new(),
        symbol_index: BTreeMap::new(),
        declarations: BTreeMap::new(),
        functions: BTreeMap::new(),
        nodes: BTreeMap::new(),
        ports: BTreeMap::new(),
        edges: BTreeSet::new(),
        callback_slots: BTreeSet::new(),
        return_selectors: BTreeMap::new(),
        contract_references: BTreeSet::new(),
        reverse_dependencies: BTreeMap::new(),
        execution: ExecutionPlan::default(),
    };
    index_project_declarations(project, &mut snapshot);
    index_type_dependencies(project, &mut snapshot);
    index_project_bodies(project, &mut snapshot)?;
    index_domain_specializations(&mut snapshot);
    index_domain_transfers(project, &mut snapshot);
    propagate_region_effects(&mut snapshot);
    Ok(snapshot)
}

fn index_domain_specializations(snapshot: &mut ProjectSnapshot) {
    let targets = snapshot
        .execution
        .call_sites
        .iter()
        .filter(|call| call.domain == ExecutionDomain::Relational)
        .filter_map(|call| call.target_region.clone())
        .collect::<BTreeSet<_>>();
    for target in targets {
        if let Some(region) = snapshot.execution.regions.get_mut(&target)
            && region.domain == ExecutionDomain::Compute
        {
            region
                .domain_constraints
                .insert(ExecutionDomain::Relational);
        }
    }
}

fn index_domain_transfers(project: &Project, snapshot: &mut ProjectSnapshot) {
    let mut transfers = Vec::new();
    for module in project.modules.values() {
        for body in &module.bodies {
            let caller_domain = body_execution_domain(module, body);
            if caller_domain != ExecutionDomain::Compute {
                continue;
            }
            let to = RegionAddress {
                function: FunctionAddress {
                    module_path: module.name.clone(),
                    function: body.function.clone(),
                },
            };
            for node in body.nodes.iter().filter(|node| node.scalar_transfer) {
                let Some((target_module, signature, target_body)) =
                    function_body_for(&project.modules, module, &node.callee)
                else {
                    continue;
                };
                let from = RegionAddress {
                    function: FunctionAddress {
                        module_path: target_module.name.clone(),
                        function: target_body.function.clone(),
                    },
                };
                transfers.push(TransferPoint {
                    source: NodeAddress {
                        function: to.function.clone(),
                        node_id: node.id.clone(),
                    },
                    from,
                    to: to.clone(),
                    value_type: canonical_type_for_module(&signature.returns, &target_module.name),
                    kind: TransferKind::ScalarResult,
                });
            }
        }
    }
    for call_site in &snapshot.execution.call_sites {
        let Some(from) = call_site.target_region.as_ref() else {
            continue;
        };
        let Some(from_region) = snapshot.execution.regions.get(from) else {
            continue;
        };
        let Some(to_region) = snapshot.execution.regions.get(&RegionAddress {
            function: call_site.call_site.function.clone(),
        }) else {
            continue;
        };
        if from_region.domain != ExecutionDomain::Relational
            || to_region.domain != ExecutionDomain::Compute
        {
            continue;
        }
        let Some(caller_module) = project
            .modules
            .get(&call_site.call_site.function.module_path)
        else {
            continue;
        };
        let Some((target_module, signature, target_body)) =
            function_body_for(&project.modules, caller_module, &call_site.callee)
        else {
            continue;
        };
        let Some((materialization_module, materialization_body, materialization)) =
            returned_collect(
                &project.modules,
                target_module,
                target_body,
                &mut BTreeSet::new(),
            )
        else {
            continue;
        };
        let Some(source) = snapshot.nodes.iter().find_map(|(address, node)| {
            (address.function.module_path == materialization_module.name
                && address.function.function == materialization_body.function
                && node.source_span == materialization.source_span)
                .then(|| address.clone())
        }) else {
            continue;
        };
        transfers.push(TransferPoint {
            from: RegionAddress {
                function: source.function.clone(),
            },
            source,
            to: RegionAddress {
                function: call_site.call_site.function.clone(),
            },
            value_type: canonical_type_for_module(&signature.returns, &target_module.name),
            kind: TransferKind::MaterializedRows,
        });
    }
    snapshot.execution.transfer_points = transfers;
}

fn snapshot_revision(project: &Project) -> String {
    let mut canonical = format!("language={} entry={:?}\n", project.language, project.entry);
    for module in project.modules.values() {
        canonical.push_str(&format!("{}={}\n", module.name, semantic_revision(module)));
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in canonical.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("fnv1a64:{hash:016x}")
}

fn index_project_declarations(project: &Project, snapshot: &mut ProjectSnapshot) {
    for module in project.modules.values() {
        snapshot
            .module_index
            .insert(module.name.clone(), module.path.clone());
        for name in &module.declared_types {
            let address = DeclarationAddress::Type(TypeAddress {
                module_path: module.name.clone(),
                type_name: name.clone(),
            });
            snapshot
                .symbol_index
                .insert(format!("{}::{name}", module.name), address.clone());
            snapshot.declarations.insert(
                address,
                module
                    .type_spans
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| module.source_span.clone()),
            );
        }
        index_signatures(module, &module.functions, false, snapshot);
        index_signatures(module, &module.external, true, snapshot);
    }
}

fn index_signatures(
    module: &Module,
    signatures: &[Signature],
    external: bool,
    snapshot: &mut ProjectSnapshot,
) {
    for signature in signatures {
        let address = FunctionAddress {
            module_path: module.name.clone(),
            function: signature.name.clone(),
        };
        let declaration = if external {
            DeclarationAddress::External(address.clone())
        } else {
            DeclarationAddress::Function(address.clone())
        };
        let qualified = format!("{}::{}", module.name, signature.name);
        snapshot.symbol_index.insert(qualified, declaration.clone());
        snapshot
            .declarations
            .insert(declaration, signature.source_span.clone());
        let body_span = module
            .bodies
            .iter()
            .find(|body| body.function == signature.name)
            .map(|body| body.source_span.clone());
        snapshot.functions.insert(
            address.clone(),
            FunctionSnapshot {
                address: address.clone(),
                signature: signature.clone(),
                external,
                body_span,
            },
        );
        for (index, type_name) in signature.arg_types.iter().enumerate() {
            insert_port(
                snapshot,
                PortAddress {
                    owner: PortOwner::Function(address.clone()),
                    kind: PortKind::Parameter(index),
                },
                Some(canonical_type_for_module(type_name, &module.name)),
                signature.source_span.clone(),
            );
        }
        insert_port(
            snapshot,
            PortAddress {
                owner: PortOwner::Function(address),
                kind: PortKind::Return,
            },
            Some(canonical_type_for_module(&signature.returns, &module.name)),
            signature.source_span.clone(),
        );
    }
}

fn canonical_type_for_module(type_name: &str, module_path: &str) -> String {
    if type_name.contains("::")
        || matches!(
            type_name,
            "Unit" | "Bool" | "Nat" | "U64" | "Text" | "Bytes"
        )
    {
        return type_name.to_owned();
    }
    for constructor in ["List", "Result"] {
        if let Some(parts) = generic_type_arguments(type_name, constructor) {
            return format!(
                "{constructor}<{}>",
                parts
                    .into_iter()
                    .map(|part| canonical_type_for_module(part, module_path))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    format!("{module_path}::{type_name}")
}

fn insert_port(
    snapshot: &mut ProjectSnapshot,
    address: PortAddress,
    type_name: Option<String>,
    source_span: SourceSpan,
) {
    snapshot.ports.insert(
        address.clone(),
        TypedPort {
            address,
            type_name,
            source_span,
        },
    );
}

fn index_type_dependencies(project: &Project, snapshot: &mut ProjectSnapshot) {
    for module in project.modules.values() {
        for signature in module.functions.iter().chain(&module.external) {
            let dependent = if module
                .external
                .iter()
                .any(|item| item.name == signature.name)
            {
                DeclarationAddress::External(FunctionAddress {
                    module_path: module.name.clone(),
                    function: signature.name.clone(),
                })
            } else {
                DeclarationAddress::Function(FunctionAddress {
                    module_path: module.name.clone(),
                    function: signature.name.clone(),
                })
            };
            for ty in signature
                .arg_types
                .iter()
                .chain(std::iter::once(&signature.returns))
            {
                add_type_dependencies(snapshot, &module.name, &dependent, ty);
            }
        }
        for (name, fields) in &module.records {
            let dependent = DeclarationAddress::Type(TypeAddress {
                module_path: module.name.clone(),
                type_name: name.clone(),
            });
            for (_, ty) in fields {
                add_type_dependencies(snapshot, &module.name, &dependent, ty);
            }
        }
    }
}

fn add_type_dependencies(
    snapshot: &mut ProjectSnapshot,
    module_path: &str,
    dependent: &DeclarationAddress,
    type_expression: &str,
) {
    for item in type_expression.split(['<', ',', '>']) {
        let item = item.trim();
        if item.is_empty() || matches!(item, "List" | "Result") {
            continue;
        }
        let qualified = if item.contains("::") {
            item.to_owned()
        } else {
            format!("{module_path}::{item}")
        };
        if let Some(target) = snapshot.symbol_index.get(&qualified) {
            snapshot
                .reverse_dependencies
                .entry(target.clone())
                .or_default()
                .insert(dependent.clone());
        }
    }
}

fn index_project_bodies(project: &Project, snapshot: &mut ProjectSnapshot) -> Result<(), Error> {
    for module in project.modules.values() {
        for clause in &module.contracts {
            let owner = FunctionAddress {
                module_path: module.name.clone(),
                function: clause.owner.clone(),
            };
            for reference in &clause.symbol_references {
                snapshot.contract_references.insert(ContractReference {
                    owner: owner.clone(),
                    kind: clause.kind.clone(),
                    path: reference.path.clone(),
                    source_span: reference.source_span.clone(),
                });
            }
        }
        for body in &module.bodies {
            index_function_body(project, module, body, snapshot)?;
        }
    }
    Ok(())
}

fn index_function_body(
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    snapshot: &mut ProjectSnapshot,
) -> Result<(), Error> {
    let function = FunctionAddress {
        module_path: module.name.clone(),
        function: body.function.clone(),
    };
    let region_address = RegionAddress {
        function: function.clone(),
    };
    let signature = module
        .functions
        .iter()
        .find(|signature| signature.name == body.function)
        .expect("every body has a function signature");
    let source_ids = body
        .nodes
        .iter()
        .map(|node| NodeAddress {
            function: function.clone(),
            node_id: node.id.clone(),
        })
        .collect();
    let transitive_effects = signature
        .effects
        .iter()
        .map(|effect| snapshot_qualified_effect(&module.name, effect))
        .collect();
    let domain = body_execution_domain(module, body);
    snapshot.execution.regions.insert(
        region_address.clone(),
        ExecutionRegion {
            address: region_address,
            domain,
            domain_constraints: BTreeSet::from([domain]),
            source_ids,
            plan_types: BTreeMap::new(),
            transitive_effects,
        },
    );
    index_body_ports_and_edges(project, module, body, snapshot)?;
    let return_calls = index_return_calls(project, module, body, snapshot)?;
    snapshot.return_selectors.insert(
        function.clone(),
        ReturnSelector {
            function,
            expression: body.return_expression.clone(),
            references: body.return_references.clone(),
            calls: return_calls,
            source_span: body.return_source_span.clone(),
        },
    );
    Ok(())
}

fn snapshot_qualified_effect(module_path: &str, effect: &str) -> String {
    let Some((operation, resource)) = effect.split_once('(') else {
        return effect.to_owned();
    };
    let resource = resource.trim_end_matches(')').trim();
    let resource = if resource.contains("::") {
        resource.to_owned()
    } else {
        format!("{module_path}::{resource}")
    };
    format!("{operation}({resource})")
}

fn index_body_ports_and_edges(
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    snapshot: &mut ProjectSnapshot,
) -> Result<(), Error> {
    let function = FunctionAddress {
        module_path: module.name.clone(),
        function: body.function.clone(),
    };
    for edge in function_edges(body) {
        let kind = match edge.kind {
            "data" => SnapshotEdgeKind::Data,
            "completion" => SnapshotEdgeKind::Completion,
            _ => SnapshotEdgeKind::ReturnBarrier,
        };
        snapshot.edges.insert(SnapshotEdge {
            function: function.clone(),
            from: edge.from,
            to: edge.to,
            kind,
        });
    }
    for node in &body.nodes {
        index_explicit_node(project, module, body, node, snapshot)?;
    }
    Ok(())
}

fn index_explicit_node(
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
    snapshot: &mut ProjectSnapshot,
) -> Result<(), Error> {
    let function = FunctionAddress {
        module_path: module.name.clone(),
        function: body.function.clone(),
    };
    let address = NodeAddress {
        function: function.clone(),
        node_id: node.id.clone(),
    };
    let result_type = infer_expression_type(&project.modules, module, body, node)?
        .or_else(|| (!node.result_type.is_empty()).then(|| node.result_type.clone()));
    if let Some(result_type) = &result_type
        && let Some(region) = snapshot.execution.regions.get_mut(&RegionAddress {
            function: function.clone(),
        })
    {
        region
            .plan_types
            .insert(address.clone(), result_type.clone());
    }
    snapshot.nodes.insert(
        address.clone(),
        NodeSnapshot {
            address: address.clone(),
            callee: node.callee.clone(),
            result_type: result_type.clone(),
            source_id: Some(node.id.clone()),
            source_span: node.source_span.clone(),
        },
    );
    insert_port(
        snapshot,
        PortAddress {
            owner: PortOwner::Node(address.clone()),
            kind: PortKind::Output,
        },
        result_type,
        node.source_span.clone(),
    );
    index_node_inputs(project, module, body, node, &address, snapshot)?;
    add_operation_call(module, &address, &node.callee, snapshot);
    index_callbacks(project, module, node, &address, snapshot);
    for (index, expression) in node
        .argument_calls
        .iter()
        .enumerate()
        .filter_map(|(index, expression)| expression.as_ref().map(|expression| (index, expression)))
    {
        let child = index_expression_tree(project, module, body, expression, snapshot)?;
        snapshot.edges.insert(SnapshotEdge {
            function: address.function.clone(),
            from: format!("@{}", child.node_id),
            to: format!("@{}.input[{index}]", address.node_id),
            kind: SnapshotEdgeKind::Data,
        });
    }
    Ok(())
}

fn index_node_inputs(
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    node: &GraphNode,
    address: &NodeAddress,
    snapshot: &mut ProjectSnapshot,
) -> Result<(), Error> {
    let mut types = node_argument_types(&project.modules, module, body, node)?;
    infer_node_argument_calls(&project.modules, module, body, node, &mut types)?;
    let callee = find_callback(&project.modules, module, &node.callee);
    for (index, value) in node.argument_values.iter().enumerate() {
        if value.starts_with('&') {
            continue;
        }
        let expected = callee
            .as_ref()
            .and_then(|signature| signature.arg_types.get(index))
            .map(|ty| {
                let origin = node
                    .callee
                    .rsplit_once("::")
                    .map_or(module.name.as_str(), |(path, _)| path);
                canonical_type(&project.modules, origin, ty)
            });
        let type_name = types.get(index).cloned().flatten().or(expected);
        insert_port(
            snapshot,
            PortAddress {
                owner: PortOwner::Node(address.clone()),
                kind: PortKind::Input(index),
            },
            type_name,
            node.source_span.clone(),
        );
    }
    Ok(())
}

fn index_callbacks(
    project: &Project,
    module: &Module,
    node: &GraphNode,
    address: &NodeAddress,
    snapshot: &mut ProjectSnapshot,
) {
    for (index, callback) in node.callbacks.iter().enumerate() {
        let signature = find_callback(&project.modules, module, callback);
        snapshot.callback_slots.insert(CallbackSlot {
            call_site: address.clone(),
            index,
            target: qualify_callee(&module.name, callback),
            parameter_types: signature
                .as_ref()
                .map(|signature| signature.arg_types.clone())
                .unwrap_or_default(),
            return_type: signature
                .map(|signature| signature.returns.clone())
                .unwrap_or_default(),
            source_span: node.source_span.clone(),
        });
        add_call_site(
            module,
            address,
            CallSiteSlot::Callback(index),
            callback,
            SnapshotEdgeKind::Callback,
            snapshot,
        );
    }
}

fn index_return_calls(
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    snapshot: &mut ProjectSnapshot,
) -> Result<Vec<NodeAddress>, Error> {
    let calls = if let Some(root) = &body.return_call {
        vec![root]
    } else {
        body.return_calls.first().into_iter().collect()
    };
    let mut addresses = Vec::new();
    for call in calls {
        let address = index_expression_tree(project, module, body, call, snapshot)?;
        snapshot.edges.insert(SnapshotEdge {
            function: address.function.clone(),
            from: format!("@{}", address.node_id),
            to: "return".into(),
            kind: SnapshotEdgeKind::Data,
        });
        addresses.push(address);
    }
    Ok(addresses)
}

fn index_expression_tree(
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    expression: &GraphNode,
    snapshot: &mut ProjectSnapshot,
) -> Result<NodeAddress, Error> {
    let address = NodeAddress {
        function: FunctionAddress {
            module_path: module.name.clone(),
            function: body.function.clone(),
        },
        node_id: format!("__expr_{}", expression.source_span.byte_start),
    };
    let result_type = infer_expression_type(&project.modules, module, body, expression)?
        .or_else(|| (!expression.result_type.is_empty()).then(|| expression.result_type.clone()));
    if let Some(result_type) = &result_type
        && let Some(region) = snapshot.execution.regions.get_mut(&RegionAddress {
            function: address.function.clone(),
        })
    {
        region
            .plan_types
            .insert(address.clone(), result_type.clone());
    }
    snapshot.nodes.insert(
        address.clone(),
        NodeSnapshot {
            address: address.clone(),
            callee: expression.callee.clone(),
            result_type: result_type.clone(),
            source_id: None,
            source_span: expression.source_span.clone(),
        },
    );
    insert_port(
        snapshot,
        PortAddress {
            owner: PortOwner::Node(address.clone()),
            kind: PortKind::Output,
        },
        result_type,
        expression.source_span.clone(),
    );
    if let Some(region) = snapshot.execution.regions.get_mut(&RegionAddress {
        function: address.function.clone(),
    }) {
        region.source_ids.insert(address.clone());
    }
    index_node_inputs(project, module, body, expression, &address, snapshot)?;
    add_operation_call(module, &address, &expression.callee, snapshot);
    index_callbacks(project, module, expression, &address, snapshot);
    for (index, child) in expression
        .argument_calls
        .iter()
        .enumerate()
        .filter_map(|(index, child)| child.as_ref().map(|child| (index, child)))
    {
        let child_address = index_expression_tree(project, module, body, child, snapshot)?;
        snapshot.edges.insert(SnapshotEdge {
            function: address.function.clone(),
            from: format!("@{}", child_address.node_id),
            to: format!("@{}.input[{index}]", address.node_id),
            kind: SnapshotEdgeKind::Data,
        });
    }
    Ok(address)
}

fn add_operation_call(
    module: &Module,
    address: &NodeAddress,
    callee: &str,
    snapshot: &mut ProjectSnapshot,
) {
    add_call_site(
        module,
        address,
        CallSiteSlot::Operation,
        callee,
        SnapshotEdgeKind::Invocation,
        snapshot,
    );
}

fn add_call_site(
    module: &Module,
    address: &NodeAddress,
    slot: CallSiteSlot,
    callee: &str,
    edge_kind: SnapshotEdgeKind,
    snapshot: &mut ProjectSnapshot,
) {
    let qualified = qualify_callee(&module.name, callee);
    let target = snapshot.symbol_index.get(&qualified).cloned();
    let target_region = target.as_ref().and_then(|target| match target {
        DeclarationAddress::Function(function)
            if snapshot
                .functions
                .get(function)
                .is_some_and(|item| !item.external) =>
        {
            Some(RegionAddress {
                function: function.clone(),
            })
        }
        _ => None,
    });
    if let Some(target) = target {
        snapshot
            .reverse_dependencies
            .entry(target)
            .or_default()
            .insert(DeclarationAddress::Function(address.function.clone()));
    }
    snapshot.edges.insert(SnapshotEdge {
        function: address.function.clone(),
        from: format!("@{}", address.node_id),
        to: qualified.clone(),
        kind: edge_kind,
    });
    let call_domain = snapshot
        .execution
        .regions
        .get(&RegionAddress {
            function: address.function.clone(),
        })
        .map(|region| region.domain)
        .unwrap_or(ExecutionDomain::Compute);
    snapshot
        .execution
        .call_sites
        .insert(CallSiteSpecialization {
            call_site: address.clone(),
            slot,
            callee: qualified,
            domain: call_domain,
            target_region,
        });
}

fn qualify_callee(module_path: &str, callee: &str) -> String {
    if callee.contains("::") {
        callee.to_owned()
    } else {
        format!("{module_path}::{callee}")
    }
}

fn propagate_region_effects(snapshot: &mut ProjectSnapshot) {
    loop {
        let prior = snapshot.execution.regions.clone();
        let mut changed = false;
        for call_site in &snapshot.execution.call_sites {
            let Some(target) = call_site.target_region.as_ref() else {
                continue;
            };
            let inherited = prior
                .get(target)
                .map(|region| region.transitive_effects.clone())
                .unwrap_or_default();
            let caller = snapshot.execution.regions.get_mut(&RegionAddress {
                function: call_site.call_site.function.clone(),
            });
            if let Some(caller) = caller {
                let before = caller.transitive_effects.len();
                caller.transitive_effects.extend(inherited);
                changed |= caller.transitive_effects.len() != before;
            }
        }
        if !changed {
            break;
        }
    }
}

pub fn affected_declarations(
    snapshot: &ProjectSnapshot,
    changed: &BTreeSet<DeclarationAddress>,
) -> BTreeSet<DeclarationAddress> {
    let mut affected = changed.clone();
    let mut pending = changed.iter().cloned().collect::<Vec<_>>();
    while let Some(declaration) = pending.pop() {
        for dependent in snapshot
            .reverse_dependencies
            .get(&declaration)
            .into_iter()
            .flatten()
        {
            if affected.insert(dependent.clone()) {
                pending.push(dependent.clone());
            }
        }
    }
    affected
}
