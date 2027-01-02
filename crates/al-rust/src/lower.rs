use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use al_core::{
    ContractKind, DeclarationAddress, ExecutionDomain, ExecutionRegion, ExternalBehavior,
    ExternalReplay, ExternalStability, FunctionAddress, FunctionBody, GraphNode, Module, Project,
    ProjectSnapshot, RegionAddress, Signature, SourceSpan, TransferPoint, TypeAddress,
    load_project, project_snapshot,
};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub enum BackendError {
    Graph(al_core::Error),
    EntryNotFound(String),
    InvalidRequest(String),
    ProviderNotBound {
        target: String,
        source_path: PathBuf,
        source_span: SourceSpan,
    },
    ProviderResolution(String),
    Unsupported {
        target: String,
        reason: String,
        source_path: Option<PathBuf>,
        span: Option<Box<SourceSpan>>,
    },
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl BackendError {
    pub const fn stage(&self) -> &'static str {
        match self {
            Self::Graph(_) => "graph",
            Self::InvalidRequest(_) => "backend-input",
            Self::ProviderNotBound { .. } | Self::ProviderResolution(_) => "provider-resolution",
            Self::Unsupported { .. } | Self::EntryNotFound(_) => "lowering",
            Self::Io { .. } => "backend-io",
        }
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Graph(error) => write!(formatter, "graph check failed: {error}"),
            Self::EntryNotFound(entry) => write!(formatter, "entry {entry:?} was not found"),
            Self::InvalidRequest(reason) => write!(formatter, "invalid backend request: {reason}"),
            Self::ProviderNotBound {
                target,
                source_path,
                source_span,
            } => write!(
                formatter,
                "provider for {target} is not bound at {}:{}:{}",
                source_path.display(),
                source_span.line_start,
                source_span.column_start,
            ),
            Self::ProviderResolution(reason) => {
                write!(formatter, "provider resolution failed: {reason}")
            }
            Self::Unsupported {
                target,
                reason,
                source_path,
                span,
            } => {
                write!(formatter, "cannot lower {target}: {reason}")?;
                if let Some(path) = source_path {
                    write!(formatter, " at {}", path.display())?;
                    if let Some(span) = span {
                        write!(formatter, ":{}:{}", span.line_start, span.column_start)?;
                    }
                } else if let Some(span) = span {
                    write!(formatter, " at {}:{}", span.line_start, span.column_start)?;
                }
                Ok(())
            }
            Self::Io { path, source } => write!(formatter, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for BackendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Graph(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            Self::EntryNotFound(_)
            | Self::InvalidRequest(_)
            | Self::ProviderNotBound { .. }
            | Self::ProviderResolution(_)
            | Self::Unsupported { .. } => None,
        }
    }
}

impl From<al_core::Error> for BackendError {
    fn from(error: al_core::Error) -> Self {
        Self::Graph(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMapEntry {
    pub generated_line: usize,
    pub module: String,
    pub function: String,
    pub node_id: String,
    pub source_path: PathBuf,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildProfile {
    Debug,
    Release,
}

impl BuildProfile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
        }
    }
}

/// An approved built-in native provider from the versioned Rust provider catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NativeProvider {
    /// Stable, pure maximum over the complete `U64` domain.
    UnsignedMaximumV1,
    /// Synchronous JSON callback transport through the generated host ABI v2.
    JsonHostCallbackV2,
}

impl NativeProvider {
    pub const fn id(self) -> &'static str {
        match self {
            Self::UnsignedMaximumV1 => "agentlang.rust.u64-maximum@1",
            Self::JsonHostCallbackV2 => "agentlang.host.json-callback@2",
        }
    }

    pub const fn catalog_revision(self) -> &'static str {
        match self {
            Self::UnsignedMaximumV1 => "agentlang.rust-builtins/1",
            Self::JsonHostCallbackV2 => "agentlang.host-bridges/2",
        }
    }

    pub const fn contract_revision(self) -> &'static str {
        match self {
            Self::UnsignedMaximumV1 => "agentlang.math.unsigned-maximum/1",
            Self::JsonHostCallbackV2 => "agentlang.host.callback-transport/2",
        }
    }

    pub const fn required_deployment_grants(self) -> &'static [&'static str] {
        match self {
            Self::UnsignedMaximumV1 => &[],
            Self::JsonHostCallbackV2 => &["host-callback"],
        }
    }

    const fn rust_symbol(self) -> Option<&'static str> {
        match self {
            Self::UnsignedMaximumV1 => Some("::std::cmp::max"),
            Self::JsonHostCallbackV2 => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderBindings {
    pub graph: BTreeMap<FunctionAddress, FunctionAddress>,
    pub native: BTreeMap<FunctionAddress, NativeProvider>,
}

/// Inputs resolved by the graph layer for one Rust lowering request.
///
/// `project` must come from `al_core::load_project`; `snapshot` must be its graph snapshot.
#[derive(Debug, Clone)]
pub struct BackendRequest<'a> {
    pub project: &'a Project,
    pub snapshot: &'a ProjectSnapshot,
    pub checked_region: ExecutionRegion,
    pub typed_bridge_contracts: Vec<TransferPoint>,
    pub selected_entry: FunctionAddress,
    pub reachable_declarations: BTreeSet<DeclarationAddress>,
    pub profile: BuildProfile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedProject {
    pub cargo_toml: String,
    pub lib_rs: String,
    pub source_map: Vec<SourceMapEntry>,
    pub profile: BuildProfile,
    pub project_revision: String,
    pub selected_entry: FunctionAddress,
    pub semantic_build_key: String,
    pub provider_bindings: ProviderBindings,
    pub required_effects: BTreeSet<String>,
}

impl GeneratedProject {
    /// Maps one Cargo `--message-format=json` compiler message to generated AgentLang code.
    pub fn map_rustc_diagnostic(&self, json_line: &str) -> Option<&SourceMapEntry> {
        let value = serde_json::from_str::<serde_json::Value>(json_line).ok()?;
        if value.get("reason")?.as_str()? != "compiler-message" {
            return None;
        }
        let spans = value.get("message")?.get("spans")?.as_array()?;
        let span = spans
            .iter()
            .find(|span| span.get("is_primary").and_then(serde_json::Value::as_bool) == Some(true))
            .or_else(|| spans.first())?;
        let file_name = span.get("file_name")?.as_str()?;
        if file_name != "src/lib.rs" && !file_name.ends_with("/src/lib.rs") {
            return None;
        }
        let generated_line = usize::try_from(span.get("line_start")?.as_u64()?).ok()?;
        self.source_map
            .iter()
            .find(|entry| entry.generated_line == generated_line)
    }

    pub fn write_to(&self, root: &Path) -> Result<(), BackendError> {
        self.write_generated_files(root)?;
        self.write_build_lock(root)
    }

    pub fn write_build_lock(&self, root: &Path) -> Result<(), BackendError> {
        let build_lock = self.build_lock_json();
        write_file(&root.join("agentlang-build-lock.json"), &build_lock)
    }

    /// Writes the generated project while preserving an existing successful build lock.
    /// Callers should use this when a later build step may fail and the old lock remains valid.
    pub fn write_to_preserving_build_lock(&self, root: &Path) -> Result<(), BackendError> {
        self.write_generated_files(root)
    }

    fn write_generated_files(&self, root: &Path) -> Result<(), BackendError> {
        let source_dir = root.join("src");
        fs::create_dir_all(&source_dir).map_err(|source| BackendError::Io {
            path: source_dir.clone(),
            source,
        })?;
        write_file(&root.join("Cargo.toml"), &self.cargo_toml)?;
        write_file(&source_dir.join("lib.rs"), &self.lib_rs)?;
        write_file(&root.join("agentlang-abi-v1.h"), host_abi_header())?;
        write_file(&root.join("agentlang-abi-v2.h"), host_abi_v2_header())?;
        let map = self.source_map_json();
        write_file(&root.join("agentlang-source-map.json"), &map)?;
        let native_providers = self.native_provider_json();
        write_file(
            &root.join("agentlang-native-providers.json"),
            &native_providers,
        )?;
        Ok(())
    }

    fn source_map_json(&self) -> String {
        let entries = self
            .source_map
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "generated_line": entry.generated_line,
                    "module": entry.module,
                    "function": entry.function,
                    "node_id": entry.node_id,
                    "source_path": entry.source_path.display().to_string(),
                    "source_span": {
                        "byte_start": entry.source_span.byte_start,
                        "byte_end": entry.source_span.byte_end,
                        "line_start": entry.source_span.line_start,
                        "column_start": entry.source_span.column_start,
                        "line_end": entry.source_span.line_end,
                        "column_end": entry.source_span.column_end,
                    }
                })
            })
            .collect::<Vec<_>>();
        serde_json::to_string_pretty(&serde_json::json!({"schema": 1, "entries": entries}))
            .expect("source map JSON is serializable")
    }

    fn compute_semantic_build_key(&self) -> String {
        let mut key = SemanticBuildKey::new();
        key.append("format", "agentlang-semantic-build-key/1");
        key.append("project_revision", &self.project_revision);
        key.append("entry_module", &self.selected_entry.module_path);
        key.append("entry_function", &self.selected_entry.function);
        key.append("profile", self.profile.as_str());
        key.append("manifest", &self.cargo_toml);
        key.append("generated_rust", &self.lib_rs);
        key.append("host_abi_header", host_abi_header());
        key.append("host_abi_v2_header", host_abi_v2_header());
        append_provider_bindings(&mut key, &self.provider_bindings);
        key.finish()
    }

    fn native_provider_json(&self) -> String {
        let entries = self
            .provider_bindings
            .native
            .iter()
            .map(|(external, provider)| {
                serde_json::json!({
                    "external": format!("{}::{}", external.module_path, external.function),
                    "provider_id": provider.id(),
                    "provider_catalog_revision": provider.catalog_revision(),
                    "contract_revision": provider.contract_revision(),
                })
            })
            .collect::<Vec<_>>();
        serde_json::to_string_pretty(&serde_json::json!({"schema": 1, "entries": entries}))
            .expect("native provider selection JSON is serializable")
    }

    pub fn build_lock_json(&self) -> String {
        serde_json::to_string_pretty(&serde_json::json!({
            "schema": 1,
            "backend": "rust",
            "project_revision": self.project_revision,
            "entry": format!("{}::{}", self.selected_entry.module_path, self.selected_entry.function),
            "profile": self.profile.as_str(),
            "semantic_build_key": self.semantic_build_key,
            "graph_providers": graph_provider_entries(&self.provider_bindings),
            "native_providers": native_provider_entries(&self.provider_bindings),
        }))
        .expect("generated build lock JSON is serializable")
    }
}

struct SemanticBuildKey(Sha256);

impl SemanticBuildKey {
    fn new() -> Self {
        Self(Sha256::new())
    }

    fn append(&mut self, label: &str, value: &str) {
        for component in [label, value] {
            let length = u64::try_from(component.len()).expect("build key component length");
            self.0.update(length.to_le_bytes());
            self.0.update(component.as_bytes());
        }
    }

    fn finish(self) -> String {
        let fingerprint = self
            .0
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("sha256:{fingerprint}")
    }
}

fn append_provider_bindings(key: &mut SemanticBuildKey, bindings: &ProviderBindings) {
    for (external, provider) in &bindings.graph {
        key.append("graph_external_module", &external.module_path);
        key.append("graph_external_function", &external.function);
        key.append("graph_provider_module", &provider.module_path);
        key.append("graph_provider_function", &provider.function);
    }
    for (external, provider) in &bindings.native {
        key.append("native_external_module", &external.module_path);
        key.append("native_external_function", &external.function);
        key.append("native_provider_id", provider.id());
        key.append("native_catalog_revision", provider.catalog_revision());
        key.append("native_contract_revision", provider.contract_revision());
    }
}

fn graph_provider_entries(bindings: &ProviderBindings) -> Vec<serde_json::Value> {
    bindings
        .graph
        .iter()
        .map(|(external, provider)| {
            serde_json::json!({
                "external": format!("{}::{}", external.module_path, external.function),
                "provider": format!("{}::{}", provider.module_path, provider.function),
            })
        })
        .collect()
}

fn native_provider_entries(bindings: &ProviderBindings) -> Vec<serde_json::Value> {
    bindings
        .native
        .iter()
        .map(|(external, provider)| {
            serde_json::json!({
                "external": format!("{}::{}", external.module_path, external.function),
                "provider_id": provider.id(),
                "provider_catalog_revision": provider.catalog_revision(),
                "contract_revision": provider.contract_revision(),
            })
        })
        .collect()
}

fn write_file(path: &Path, content: &str) -> Result<(), BackendError> {
    fs::write(path, content).map_err(|source| BackendError::Io {
        path: path.to_path_buf(),
        source,
    })
}

#[derive(Debug, Clone, Copy)]
enum ExpressionContext {
    Body,
    Contract,
}

#[derive(Clone, Copy)]
struct LoweringContext<'a> {
    project: &'a Project,
    function_names: &'a std::collections::BTreeMap<FunctionAddress, String>,
    entry_module_name: &'a str,
    host_callbacks_enabled: bool,
}

#[derive(Default)]
struct GeneratedOutput {
    source: String,
    source_map: Vec<SourceMapEntry>,
}

struct BuildSelection<'a> {
    entry: FunctionAddress,
    profile: BuildProfile,
    bindings: &'a ProviderBindings,
}

pub fn compile_project(
    path: &Path,
    entry: &str,
    profile: BuildProfile,
) -> Result<GeneratedProject, BackendError> {
    compile_project_with_graph_providers(path, entry, profile, &BTreeMap::new())
}

pub fn compile_project_with_graph_providers(
    path: &Path,
    entry: &str,
    profile: BuildProfile,
    graph_provider_bindings: &BTreeMap<FunctionAddress, FunctionAddress>,
) -> Result<GeneratedProject, BackendError> {
    let bindings = ProviderBindings {
        graph: graph_provider_bindings.clone(),
        ..ProviderBindings::default()
    };
    compile_project_with_provider_bindings(path, entry, profile, &bindings)
}

/// Compiles a project using only native providers from the approved Rust catalog.
pub fn compile_project_with_native_providers(
    path: &Path,
    entry: &str,
    profile: BuildProfile,
    native_provider_bindings: &BTreeMap<FunctionAddress, NativeProvider>,
) -> Result<GeneratedProject, BackendError> {
    let bindings = ProviderBindings {
        native: native_provider_bindings.clone(),
        ..ProviderBindings::default()
    };
    compile_project_with_provider_bindings(path, entry, profile, &bindings)
}

/// Compiles a project with explicit graph and approved native provider bindings.
pub fn compile_project_with_provider_bindings(
    path: &Path,
    entry: &str,
    profile: BuildProfile,
    bindings: &ProviderBindings,
) -> Result<GeneratedProject, BackendError> {
    let project = load_project(path)?;
    let snapshot = project_snapshot(&project)?;
    let selection = BuildSelection {
        entry: entry_address(entry)?,
        profile,
        bindings,
    };
    let request = backend_request_for_entry(&project, &snapshot, selection)?;
    lower_checked_region_with_providers(request, bindings)
}

fn backend_request_for_entry<'a>(
    project: &'a Project,
    snapshot: &'a ProjectSnapshot,
    selection: BuildSelection<'_>,
) -> Result<BackendRequest<'a>, BackendError> {
    let reachable = reachable_functions(project, &selection.entry, selection.bindings)?;
    let region_address = RegionAddress {
        function: selection.entry.clone(),
    };
    let checked_region = snapshot
        .execution
        .regions
        .get(&region_address)
        .cloned()
        .ok_or_else(|| BackendError::EntryNotFound(format_function(&selection.entry)))?;
    Ok(BackendRequest {
        project,
        snapshot,
        checked_region,
        typed_bridge_contracts: reachable_bridge_contracts(snapshot, &reachable),
        reachable_declarations: reachable_declarations(project, &reachable),
        selected_entry: selection.entry,
        profile: selection.profile,
    })
}

/// Lowers one checked compute region and its verified reachable declaration closure.
pub fn lower_checked_region(request: BackendRequest<'_>) -> Result<GeneratedProject, BackendError> {
    lower_checked_region_with_providers(request, &ProviderBindings::default())
}

fn lower_checked_region_with_providers(
    request: BackendRequest<'_>,
    provider_bindings: &ProviderBindings,
) -> Result<GeneratedProject, BackendError> {
    validate_provider_bindings(request.project, provider_bindings)?;
    let reachable = validate_request(&request, provider_bindings)?;
    ensure_no_linked_recursion(request.project, &reachable, &provider_bindings.graph)?;
    ensure_compute_regions(request.snapshot, &reachable)?;
    ensure_supported_cross_module_types(request.project, &request.selected_entry, &reachable)?;
    let mut generated = emit_generated_project(&request, &reachable, provider_bindings)?;
    generated.semantic_build_key = generated.compute_semantic_build_key();
    Ok(generated)
}

fn validate_provider_bindings(
    project: &Project,
    bindings: &ProviderBindings,
) -> Result<(), BackendError> {
    validate_graph_provider_bindings(project, &bindings.graph)?;
    validate_native_provider_bindings(project, &bindings.native)?;
    if bindings
        .graph
        .keys()
        .any(|external| bindings.native.contains_key(external))
    {
        return Err(BackendError::ProviderResolution(
            "an external declaration cannot have both graph and native providers".into(),
        ));
    }
    Ok(())
}

fn emit_generated_project(
    request: &BackendRequest<'_>,
    reachable: &BTreeSet<FunctionAddress>,
    provider_bindings: &ProviderBindings,
) -> Result<GeneratedProject, BackendError> {
    let required_effects = required_effects_for_entry(request.project, reachable)?;
    let (lib_rs, source_map) = emit_project(
        request.project,
        reachable,
        &request.selected_entry,
        provider_bindings,
    )?;
    Ok(GeneratedProject {
        cargo_toml: generated_manifest(),
        lib_rs,
        source_map,
        profile: request.profile,
        project_revision: request.snapshot.revision.clone(),
        selected_entry: request.selected_entry.clone(),
        semantic_build_key: String::new(),
        provider_bindings: provider_bindings.clone(),
        required_effects,
    })
}

fn required_effects_for_entry(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
) -> Result<BTreeSet<String>, BackendError> {
    reachable
        .iter()
        .try_fold(BTreeSet::new(), |mut required, address| {
            required.extend(required_effects_for_declaration(project, address)?);
            Ok(required)
        })
}

fn required_effects_for_declaration(
    project: &Project,
    address: &FunctionAddress,
) -> Result<BTreeSet<String>, BackendError> {
    let (module, signature) = find_reachable_declaration(project, address)?;
    signature
        .effects
        .iter()
        .map(|effect| {
            let (mode, resource) = checked_effect_parts(effect, address)?;
            let resource = qualify_effect_resource(resource, &module.name);
            Ok(format!("{mode}({resource})"))
        })
        .collect()
}

fn find_reachable_declaration<'a>(
    project: &'a Project,
    address: &FunctionAddress,
) -> Result<(&'a Module, &'a Signature), BackendError> {
    let module = project
        .modules
        .get(&address.module_path)
        .ok_or_else(|| missing_reachable_module(address))?;
    let signature = module
        .functions
        .iter()
        .chain(&module.external)
        .find(|signature| signature.name == address.function)
        .ok_or_else(|| missing_reachable_signature(address))?;
    Ok((module, signature))
}

fn missing_reachable_module(address: &FunctionAddress) -> BackendError {
    BackendError::InvalidRequest(format!(
        "reachable declaration module {} is missing",
        address.module_path
    ))
}

fn missing_reachable_signature(address: &FunctionAddress) -> BackendError {
    BackendError::InvalidRequest(format!(
        "reachable declaration {} has no signature",
        format_function(address)
    ))
}

fn checked_effect_parts<'a>(
    effect: &'a str,
    address: &FunctionAddress,
) -> Result<(&'a str, &'a str), BackendError> {
    let (mode, resource) =
        split_checked_effect(effect).ok_or_else(|| invalid_checked_effect(effect, address))?;
    if !matches!(mode, "read" | "write" | "observe") || resource.is_empty() {
        return Err(invalid_checked_effect(effect, address));
    }
    Ok((mode, resource))
}

fn split_checked_effect(effect: &str) -> Option<(&str, &str)> {
    let (mode, resource) = effect.split_once('(')?;
    Some((mode, resource.strip_suffix(')')?))
}

fn invalid_checked_effect(effect: &str, address: &FunctionAddress) -> BackendError {
    BackendError::InvalidRequest(format!(
        "invalid checked effect {effect:?} on {}",
        format_function(address)
    ))
}

fn qualify_effect_resource(resource: &str, module_name: &str) -> String {
    if resource.contains("::") {
        resource.to_owned()
    } else {
        format!("{module_name}::{resource}")
    }
}

fn validate_request(
    request: &BackendRequest<'_>,
    provider_bindings: &ProviderBindings,
) -> Result<BTreeSet<FunctionAddress>, BackendError> {
    let current_snapshot = project_snapshot(request.project)?;
    if current_snapshot != *request.snapshot {
        return Err(BackendError::InvalidRequest(
            "snapshot does not describe the supplied checked project".into(),
        ));
    }
    validate_region_input(request)?;
    validate_reachable_inputs(request, provider_bindings)
}

fn validate_region_input(request: &BackendRequest<'_>) -> Result<(), BackendError> {
    let expected_address = RegionAddress {
        function: request.selected_entry.clone(),
    };
    if request.checked_region.address != expected_address
        || request.snapshot.execution.regions.get(&expected_address)
            != Some(&request.checked_region)
    {
        return Err(BackendError::InvalidRequest(
            "checked region does not match the selected entry and snapshot".into(),
        ));
    }
    Ok(())
}

fn validate_reachable_inputs(
    request: &BackendRequest<'_>,
    provider_bindings: &ProviderBindings,
) -> Result<BTreeSet<FunctionAddress>, BackendError> {
    let reachable =
        reachable_functions(request.project, &request.selected_entry, provider_bindings)?;
    validate_provider_binding_reachability(request.project, &reachable, provider_bindings)?;
    let declarations = reachable_declarations(request.project, &reachable);
    if declarations != request.reachable_declarations {
        return Err(BackendError::InvalidRequest(
            "reachable declarations do not match the selected entry closure".into(),
        ));
    }
    if reachable_bridge_contracts(request.snapshot, &reachable) != request.typed_bridge_contracts {
        return Err(BackendError::InvalidRequest(
            "typed bridge contracts do not match the checked execution plan".into(),
        ));
    }
    Ok(reachable)
}

fn validate_provider_binding_reachability(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
    bindings: &ProviderBindings,
) -> Result<(), BackendError> {
    let reachable_externals = reachable_external_targets(project, reachable)?;
    for external in bindings.graph.keys().chain(bindings.native.keys()) {
        if !reachable_externals.contains(external) {
            return Err(BackendError::ProviderResolution(format!(
                "provider binding for {} is outside the selected entry closure",
                format_function(external)
            )));
        }
    }
    Ok(())
}

fn reachable_external_targets(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
) -> Result<BTreeSet<FunctionAddress>, BackendError> {
    let mut externals = BTreeSet::new();
    for address in reachable {
        let module = project
            .modules
            .get(&address.module_path)
            .ok_or_else(|| BackendError::EntryNotFound(format_function(address)))?;
        let body = find_body(module, address)?;
        externals.extend(
            body_targets(project, module, body)
                .into_iter()
                .filter(|target| is_external_target(project, target)),
        );
    }
    Ok(externals)
}

fn is_external_target(project: &Project, target: &FunctionAddress) -> bool {
    project
        .modules
        .get(&target.module_path)
        .is_some_and(|module| {
            module
                .external
                .iter()
                .any(|signature| signature.name == target.function)
        })
}

fn reachable_declarations(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
) -> BTreeSet<DeclarationAddress> {
    let mut declarations = reachable
        .iter()
        .cloned()
        .map(DeclarationAddress::Function)
        .collect::<BTreeSet<_>>();
    declarations.extend(
        reachable_type_addresses(project, reachable)
            .into_iter()
            .map(DeclarationAddress::Type),
    );
    declarations
}

fn reachable_bridge_contracts(
    snapshot: &ProjectSnapshot,
    reachable: &BTreeSet<FunctionAddress>,
) -> Vec<TransferPoint> {
    snapshot
        .execution
        .transfer_points
        .iter()
        .filter(|bridge| {
            reachable.contains(&bridge.from.function) || reachable.contains(&bridge.to.function)
        })
        .cloned()
        .collect()
}

fn format_function(address: &FunctionAddress) -> String {
    format!("{}::{}", address.module_path, address.function)
}

fn entry_address(entry: &str) -> Result<FunctionAddress, BackendError> {
    let Some((module_path, function)) = entry.rsplit_once("::") else {
        return Err(BackendError::EntryNotFound(entry.to_owned()));
    };
    Ok(FunctionAddress {
        module_path: module_path.to_owned(),
        function: function.to_owned(),
    })
}

fn validate_graph_provider_bindings(
    project: &Project,
    bindings: &BTreeMap<FunctionAddress, FunctionAddress>,
) -> Result<(), BackendError> {
    for (external, provider) in bindings {
        validate_graph_provider_binding(project, external, provider)?;
    }
    Ok(())
}

fn validate_native_provider_bindings(
    project: &Project,
    bindings: &BTreeMap<FunctionAddress, NativeProvider>,
) -> Result<(), BackendError> {
    for (external, provider) in bindings {
        let (module, signature) = find_external_signature(project, external)?;
        if !native_provider_matches(module, signature, external, *provider) {
            return Err(BackendError::ProviderResolution(format!(
                "native provider {} from catalog {} does not match contract {} for external {}",
                provider.id(),
                provider.catalog_revision(),
                provider.contract_revision(),
                format_function(external)
            )));
        }
    }
    Ok(())
}

fn native_provider_matches(
    module: &Module,
    signature: &Signature,
    external: &FunctionAddress,
    provider: NativeProvider,
) -> bool {
    match provider {
        NativeProvider::UnsignedMaximumV1 => {
            unsigned_maximum_signature_matches(signature)
                && unsigned_maximum_contract_matches(module, external)
        }
        NativeProvider::JsonHostCallbackV2 => {
            !signature.pure
                && !signature.effects.is_empty()
                && signature.behavior
                    == Some(ExternalBehavior {
                        stability: ExternalStability::Variable,
                        replay: ExternalReplay::Once,
                    })
        }
    }
}

fn unsigned_maximum_signature_matches(signature: &Signature) -> bool {
    signature.args.iter().map(String::as_str).eq(["a", "b"])
        && signature
            .arg_types
            .iter()
            .map(String::as_str)
            .eq(["U64", "U64"])
        && signature.returns == "U64"
        && signature.pure
        && signature.effects.is_empty()
        && signature.behavior
            == Some(ExternalBehavior {
                stability: ExternalStability::Stable,
                replay: ExternalReplay::Idempotent,
            })
}

fn unsigned_maximum_contract_matches(module: &Module, external: &FunctionAddress) -> bool {
    let expected = BTreeSet::from([
        (ContractKind::Ensures, "core::ge(result, a)".to_owned()),
        (ContractKind::Ensures, "core::ge(result, b)".to_owned()),
        (
            ContractKind::Ensures,
            "core::or(core::eq(result, a), core::eq(result, b))".to_owned(),
        ),
    ]);
    let actual = module
        .contracts
        .iter()
        .filter(|clause| clause.owner == external.function)
        .map(|clause| (clause.kind.clone(), clause.expression.trim().to_owned()))
        .collect::<BTreeSet<_>>();
    actual == expected
}

fn validate_graph_provider_binding(
    project: &Project,
    external: &FunctionAddress,
    provider: &FunctionAddress,
) -> Result<(), BackendError> {
    let (external_module, external_signature) = find_external_signature(project, external)?;
    let (provider_module, provider_signature) = find_graph_provider(project, provider)?;
    if !same_provider_signature(external_signature, provider_signature)
        || !same_provider_contracts(external_module, provider_module, external, provider)
    {
        return Err(BackendError::ProviderResolution(format!(
            "graph provider {} does not match external {}",
            format_function(provider),
            format_function(external)
        )));
    }
    Ok(())
}

fn find_external_signature<'a>(
    project: &'a Project,
    address: &FunctionAddress,
) -> Result<(&'a Module, &'a Signature), BackendError> {
    project
        .modules
        .get(&address.module_path)
        .and_then(|module| {
            module
                .external
                .iter()
                .find(|signature| signature.name == address.function)
                .map(|signature| (module, signature))
        })
        .ok_or_else(|| {
            BackendError::ProviderResolution(format!(
                "{} is not an external declaration",
                format_function(address)
            ))
        })
}

fn find_graph_provider<'a>(
    project: &'a Project,
    address: &FunctionAddress,
) -> Result<(&'a Module, &'a Signature), BackendError> {
    project
        .modules
        .get(&address.module_path)
        .and_then(|module| {
            module
                .functions
                .iter()
                .find(|signature| signature.name == address.function)
                .map(|signature| (module, signature))
        })
        .ok_or_else(|| {
            BackendError::ProviderResolution(format!(
                "{} is not an AgentLang function",
                format_function(address)
            ))
        })
}

fn same_provider_signature(external: &Signature, provider: &Signature) -> bool {
    external.arg_types == provider.arg_types
        && external.returns == provider.returns
        && external.pure == provider.pure
        && external.effects == provider.effects
}

fn same_provider_contracts(
    external_module: &Module,
    provider_module: &Module,
    external: &FunctionAddress,
    provider: &FunctionAddress,
) -> bool {
    let obligations = |module: &Module, owner: &str| {
        module
            .contracts
            .iter()
            .filter(|clause| clause.owner == owner)
            .map(|clause| (clause.kind.clone(), clause.expression.trim().to_owned()))
            .collect::<BTreeSet<_>>()
    };
    obligations(external_module, &external.function)
        == obligations(provider_module, &provider.function)
}

fn ensure_no_linked_recursion(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
    bindings: &BTreeMap<FunctionAddress, FunctionAddress>,
) -> Result<(), BackendError> {
    let call_graph = reachable_call_graph(project, reachable, bindings)?;
    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    if call_graph
        .keys()
        .any(|address| call_graph_has_cycle(address, &call_graph, &mut visiting, &mut visited))
    {
        return Err(BackendError::InvalidRequest(
            "graph provider bindings introduce linked recursion".into(),
        ));
    }
    Ok(())
}

fn reachable_call_graph(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
    bindings: &BTreeMap<FunctionAddress, FunctionAddress>,
) -> Result<BTreeMap<FunctionAddress, BTreeSet<FunctionAddress>>, BackendError> {
    let mut call_graph = BTreeMap::new();
    for address in reachable {
        let module = project
            .modules
            .get(&address.module_path)
            .ok_or_else(|| BackendError::EntryNotFound(format_function(address)))?;
        let body = find_body(module, address)?;
        let targets = body_targets(project, module, body)
            .into_iter()
            .map(|target| bindings.get(&target).cloned().unwrap_or(target))
            .filter(|target| reachable.contains(target))
            .collect();
        call_graph.insert(address.clone(), targets);
    }
    Ok(call_graph)
}

fn call_graph_has_cycle(
    address: &FunctionAddress,
    call_graph: &BTreeMap<FunctionAddress, BTreeSet<FunctionAddress>>,
    visiting: &mut BTreeSet<FunctionAddress>,
    visited: &mut BTreeSet<FunctionAddress>,
) -> bool {
    if visited.contains(address) {
        return false;
    }
    if !visiting.insert(address.clone()) {
        return true;
    }
    let cycle = call_graph.get(address).is_some_and(|targets| {
        targets
            .iter()
            .any(|target| call_graph_has_cycle(target, call_graph, visiting, visited))
    });
    visiting.remove(address);
    visited.insert(address.clone());
    cycle
}

fn reachable_functions(
    project: &Project,
    entry: &FunctionAddress,
    bindings: &ProviderBindings,
) -> Result<BTreeSet<FunctionAddress>, BackendError> {
    let mut pending = vec![entry.clone()];
    let mut reachable = BTreeSet::new();
    while let Some(address) = pending.pop() {
        let module = project.modules.get(&address.module_path).ok_or_else(|| {
            BackendError::EntryNotFound(format!("{}::{}", address.module_path, address.function))
        })?;
        let Some(signature) = module
            .functions
            .iter()
            .find(|item| item.name == address.function)
        else {
            enqueue_graph_provider(module, &address, bindings, &mut pending)?;
            continue;
        };
        if !reachable.insert(address.clone()) {
            continue;
        }
        let body = module
            .bodies
            .iter()
            .find(|item| item.function == signature.name)
            .ok_or_else(|| {
                BackendError::EntryNotFound(format!(
                    "{}::{}",
                    address.module_path, address.function
                ))
            })?;
        pending.extend(body_targets(project, module, body));
    }
    Ok(reachable)
}

fn enqueue_graph_provider(
    module: &Module,
    external: &FunctionAddress,
    bindings: &ProviderBindings,
    pending: &mut Vec<FunctionAddress>,
) -> Result<(), BackendError> {
    let signature = module
        .external
        .iter()
        .find(|item| item.name == external.function)
        .ok_or_else(|| BackendError::EntryNotFound(format_function(external)))?;
    if bindings.native.contains_key(external) {
        return Ok(());
    }
    let provider = bindings
        .graph
        .get(external)
        .ok_or_else(|| BackendError::ProviderNotBound {
            target: format_function(external),
            source_path: module.path.clone(),
            source_span: signature.source_span.clone(),
        })?;
    pending.push(provider.clone());
    Ok(())
}

fn body_targets(project: &Project, module: &Module, body: &FunctionBody) -> Vec<FunctionAddress> {
    let mut targets = BTreeSet::new();
    for node in body
        .nodes
        .iter()
        .chain(&body.return_calls)
        .chain(body.return_call.iter())
    {
        collect_node_targets(project, module, node, &mut targets);
    }
    targets.into_iter().collect()
}

fn collect_node_targets(
    project: &Project,
    module: &Module,
    node: &GraphNode,
    targets: &mut BTreeSet<FunctionAddress>,
) {
    if let Some(target) = resolve_function(project, module, &node.callee) {
        targets.insert(target);
    }
    for callback in &node.callbacks {
        if let Some(target) = resolve_function(project, module, callback) {
            targets.insert(target);
        }
    }
    for nested in &node.nested_calls {
        collect_node_targets(project, module, nested, targets);
    }
    for nested in node.argument_calls.iter().flatten() {
        collect_node_targets(project, module, nested, targets);
    }
}

fn resolve_function(project: &Project, module: &Module, name: &str) -> Option<FunctionAddress> {
    let name = name.trim_start_matches('&');
    if name.starts_with("core::")
        || module.records.contains_key(name)
        || module.enums.contains_key(name)
    {
        return None;
    }
    let (module_path, function) = name
        .rsplit_once("::")
        .map_or((module.name.as_str(), name), |parts| parts);
    let candidate = FunctionAddress {
        module_path: module_path.to_owned(),
        function: function.to_owned(),
    };
    project
        .modules
        .get(module_path)
        .filter(|target_module| {
            target_module
                .functions
                .iter()
                .any(|item| item.name == function)
                || target_module
                    .external
                    .iter()
                    .any(|item| item.name == function)
        })
        .map(|_| candidate)
}

fn ensure_compute_regions(
    snapshot: &ProjectSnapshot,
    reachable: &BTreeSet<FunctionAddress>,
) -> Result<(), BackendError> {
    for address in reachable {
        let region_address = RegionAddress {
            function: address.clone(),
        };
        let Some(region) = snapshot.execution.regions.get(&region_address) else {
            return Err(BackendError::EntryNotFound(format!(
                "{}::{}",
                address.module_path, address.function
            )));
        };
        if region.domain != ExecutionDomain::Compute {
            return Err(BackendError::Unsupported {
                target: format!("{}::{}", address.module_path, address.function),
                reason: "the Rust backend lowers compute regions only".into(),
                source_path: snapshot.module_index.get(&address.module_path).cloned(),
                span: snapshot
                    .declarations
                    .get(&al_core::DeclarationAddress::Function(address.clone()))
                    .cloned()
                    .map(Box::new),
            });
        }
    }
    Ok(())
}

fn emit_project(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
    entry: &FunctionAddress,
    provider_bindings: &ProviderBindings,
) -> Result<(String, Vec<SourceMapEntry>), BackendError> {
    let reachable_types = reachable_type_addresses(project, reachable);
    let abi_module_name = host_abi_module_name(project, entry, &reachable_types);
    let module_count = reachable
        .iter()
        .map(|address| address.module_path.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    let mut allocated_names = BTreeSet::from([rust_ident(&entry.function)]);
    let mut function_names = reachable
        .iter()
        .enumerate()
        .map(|(index, address)| {
            let name = if address == entry || module_count == 1 {
                rust_ident(&address.function)
            } else {
                let base = format!("__agentlang_fn_{index}_{}", address.function);
                let mut candidate = base.clone();
                let mut suffix = 0;
                while !allocated_names.insert(candidate.clone()) {
                    suffix += 1;
                    candidate = format!("{base}_{suffix}");
                }
                candidate
            };
            (address.clone(), name)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    for (external, provider) in &provider_bindings.graph {
        if let Some(generated_name) = function_names.get(provider).cloned() {
            function_names.insert(external.clone(), generated_name);
        }
    }
    for (external, provider) in &provider_bindings.native {
        let generated_name = provider.rust_symbol().map_or_else(
            || {
                let index = provider_bindings
                    .native
                    .keys()
                    .position(|candidate| candidate == external)
                    .expect("native provider key came from the same map");
                format!("{abi_module_name}::__agentlang_external_{index}")
            },
            str::to_owned,
        );
        function_names.insert(external.clone(), generated_name);
    }

    let mut generated = GeneratedOutput::default();
    let generated_type_modules = generated_type_modules(&reachable_types);
    let nat_needed = needs_nat(project, reachable, &reachable_types);
    if nat_needed {
        emit_nat(&mut generated.source);
    }
    if needs_add(project, reachable) {
        emit_add_support(nat_needed, &mut generated.source);
    }
    let sub_needed = needs_sub(project, reachable);
    let rem_needed = needs_rem(project, reachable);
    if sub_needed || (rem_needed && nat_needed) {
        emit_sub_support(nat_needed, &mut generated.source);
    }
    if needs_mul(project, reachable) {
        emit_mul_support(nat_needed, &mut generated.source);
    }
    if rem_needed {
        emit_rem_support(nat_needed, &mut generated.source);
    }
    for module_name in generated_type_modules {
        let module = project
            .modules
            .get(&module_name)
            .ok_or_else(|| BackendError::EntryNotFound(module_name.clone()))?;
        emit_records(
            project,
            module,
            &entry.module_path,
            &reachable_types,
            &mut generated.source,
        )?;
        emit_enums(
            module,
            &entry.module_path,
            &reachable_types,
            &mut generated.source,
        );
    }
    if needs_iterate_while(project, reachable) {
        generated.source.push_str("fn iterate_while<S: Clone>(mut state: S, predicate: fn(S) -> bool, step: fn(S) -> S) -> S {\n    while predicate(state.clone()) {\n        state = step(state);\n    }\n    state\n}\n\n");
    }
    if needs_ordering(project, reachable) {
        emit_ordering_support(nat_needed, &mut generated.source);
    }
    let context = LoweringContext {
        project,
        function_names: &function_names,
        entry_module_name: &entry.module_path,
        host_callbacks_enabled: provider_bindings
            .native
            .values()
            .any(|provider| *provider == NativeProvider::JsonHostCallbackV2),
    };

    for address in reachable {
        let module = project.modules.get(&address.module_path).ok_or_else(|| {
            BackendError::EntryNotFound(format!("{}::{}", address.module_path, address.function))
        })?;
        let signature = find_signature(module, address)?;
        let body = find_body(module, address)?;
        let generated_name = function_names.get(address).ok_or_else(|| {
            BackendError::EntryNotFound(format!("{}::{}", address.module_path, address.function))
        })?;
        emit_function(
            &context,
            module,
            signature,
            body,
            generated_name,
            address == entry,
            &mut generated,
        )?;
    }
    let entry_module = project.modules.get(&entry.module_path).ok_or_else(|| {
        BackendError::EntryNotFound(format!("{}::{}", entry.module_path, entry.function))
    })?;
    let entry_signature = find_signature(entry_module, entry)?;
    let entry_name = function_names.get(entry).ok_or_else(|| {
        BackendError::EntryNotFound(format!("{}::{}", entry.module_path, entry.function))
    })?;
    emit_host_abi(
        HostAbiContext {
            project,
            entry_module,
            signature: entry_signature,
            entry_name,
            entry,
            reachable_types: &reachable_types,
            nat_needed,
            provider_bindings,
            abi_module_name: &abi_module_name,
        },
        &mut generated.source,
    )?;
    Ok((generated.source, generated.source_map))
}

fn reachable_type_addresses(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
) -> BTreeSet<TypeAddress> {
    expand_reachable_types(project, reachable_type_seeds(project, reachable))
}

fn reachable_type_seeds(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
) -> Vec<TypeAddress> {
    let mut pending = Vec::new();
    for address in reachable {
        append_function_type_addresses(project, address, &mut pending);
    }
    pending
}

fn append_function_type_addresses(
    project: &Project,
    address: &FunctionAddress,
    pending: &mut Vec<TypeAddress>,
) {
    let Some(module) = project.modules.get(&address.module_path) else {
        return;
    };
    append_signature_type_addresses(project, module, &address.function, pending);
    append_body_type_addresses(project, module, &address.function, pending);
}

fn append_signature_type_addresses(
    project: &Project,
    module: &Module,
    function_name: &str,
    pending: &mut Vec<TypeAddress>,
) {
    let Some(signature) = module
        .functions
        .iter()
        .find(|signature| signature.name == function_name)
    else {
        return;
    };
    collect_signature_type_addresses(project, module, signature, pending);
}

fn collect_signature_type_addresses(
    project: &Project,
    module: &Module,
    signature: &Signature,
    pending: &mut Vec<TypeAddress>,
) {
    signature
        .arg_types
        .iter()
        .chain(std::iter::once(&signature.returns))
        .for_each(|type_name| collect_type_addresses(project, &module.name, type_name, pending));
}

fn append_body_type_addresses(
    project: &Project,
    module: &Module,
    function_name: &str,
    pending: &mut Vec<TypeAddress>,
) {
    let Some(body) = module
        .bodies
        .iter()
        .find(|body| body.function == function_name)
    else {
        return;
    };
    body.nodes
        .iter()
        .chain(&body.return_calls)
        .chain(body.return_call.iter())
        .for_each(|node| collect_node_type_addresses(project, &module.name, node, pending));
}

fn expand_reachable_types(
    project: &Project,
    mut pending: Vec<TypeAddress>,
) -> BTreeSet<TypeAddress> {
    let mut reachable_types = BTreeSet::new();
    while let Some(address) = pending.pop() {
        if !reachable_types.insert(address.clone()) {
            continue;
        }
        if let Some(fields) = project
            .modules
            .get(&address.module_path)
            .and_then(|module| module.records.get(&address.type_name))
        {
            for (_, type_name) in fields {
                collect_type_addresses(project, &address.module_path, type_name, &mut pending);
            }
        }
    }
    reachable_types
}

fn collect_node_type_addresses(
    project: &Project,
    module_name: &str,
    node: &GraphNode,
    pending: &mut Vec<TypeAddress>,
) {
    collect_type_addresses(project, module_name, &node.result_type, pending);
    for nested in &node.nested_calls {
        collect_node_type_addresses(project, module_name, nested, pending);
    }
    for nested in node.argument_calls.iter().flatten() {
        collect_node_type_addresses(project, module_name, nested, pending);
    }
}

fn collect_type_addresses(
    project: &Project,
    module_name: &str,
    type_name: &str,
    pending: &mut Vec<TypeAddress>,
) {
    if let Some(element_type) = type_name
        .strip_prefix("List<")
        .and_then(|item| item.strip_suffix('>'))
    {
        collect_type_addresses(project, module_name, element_type, pending);
    } else if let Some((success_type, error_type)) = result_type_arguments(type_name) {
        collect_type_addresses(project, module_name, success_type, pending);
        collect_type_addresses(project, module_name, error_type, pending);
    } else {
        append_nominal_type_address(project, module_name, type_name, pending);
    }
}

fn append_nominal_type_address(
    project: &Project,
    module_name: &str,
    type_name: &str,
    pending: &mut Vec<TypeAddress>,
) {
    let (type_module_name, nominal_name) = type_name
        .rsplit_once("::")
        .unwrap_or((module_name, type_name));
    let Some(type_module) = project.modules.get(type_module_name) else {
        return;
    };
    if type_module.records.contains_key(nominal_name)
        || type_module.enums.contains_key(nominal_name)
    {
        pending.push(TypeAddress {
            module_path: type_module_name.to_owned(),
            type_name: nominal_name.to_owned(),
        });
    }
}

fn generated_type_modules(reachable_types: &BTreeSet<TypeAddress>) -> BTreeSet<String> {
    reachable_types
        .iter()
        .map(|address| address.module_path.clone())
        .collect()
}

fn needs_nat(
    project: &Project,
    reachable: &BTreeSet<FunctionAddress>,
    reachable_types: &BTreeSet<TypeAddress>,
) -> bool {
    reachable
        .iter()
        .any(|address| function_uses_nat(project, address))
        || reachable_types
            .iter()
            .any(|address| record_uses_nat(project, address))
}

fn function_uses_nat(project: &Project, address: &FunctionAddress) -> bool {
    let Some(module) = project.modules.get(&address.module_path) else {
        return false;
    };
    signature_uses_nat(module, &address.function) || body_uses_nat(module, &address.function)
}

fn signature_uses_nat(module: &Module, function_name: &str) -> bool {
    module
        .functions
        .iter()
        .find(|signature| signature.name == function_name)
        .is_some_and(|signature| {
            signature.returns.contains("Nat")
                || signature
                    .arg_types
                    .iter()
                    .any(|type_name| type_name.contains("Nat"))
        })
}

fn body_uses_nat(module: &Module, function_name: &str) -> bool {
    module
        .bodies
        .iter()
        .find(|body| body.function == function_name)
        .is_some_and(|body| {
            body.nodes
                .iter()
                .chain(&body.return_calls)
                .chain(body.return_call.iter())
                .any(node_uses_nat)
        })
}

fn node_uses_nat(node: &GraphNode) -> bool {
    node.result_type.contains("Nat")
        || node.nested_calls.iter().any(node_uses_nat)
        || node.argument_calls.iter().flatten().any(node_uses_nat)
}

fn record_uses_nat(project: &Project, address: &TypeAddress) -> bool {
    project
        .modules
        .get(&address.module_path)
        .and_then(|module| module.records.get(&address.type_name))
        .is_some_and(|fields| {
            fields
                .iter()
                .any(|(_, type_name)| type_name.contains("Nat"))
        })
}

fn emit_records(
    project: &Project,
    module: &Module,
    entry_module_name: &str,
    reachable_types: &BTreeSet<TypeAddress>,
    output: &mut String,
) -> Result<(), BackendError> {
    if !module
        .records
        .keys()
        .any(|name| type_is_reachable(reachable_types, &module.name, name))
    {
        return Ok(());
    }
    let is_entry_module = module.name == entry_module_name;
    if !is_entry_module {
        output.push_str(&format!("pub mod {} {{\n", record_module_name(module)));
    }
    let indent = if is_entry_module { "" } else { "    " };
    let visibility = "pub ";
    let field_visibility = visibility;
    for (name, fields) in &module.records {
        if !type_is_reachable(reachable_types, &module.name, name) {
            continue;
        }
        output.push_str(&format!("{indent}#[derive(Clone, Debug, PartialEq, Eq)]\n"));
        output.push_str(&format!(
            "{indent}{visibility}struct {} {{\n",
            rust_ident(name)
        ));
        for (field, field_type) in fields {
            let mapped = rust_type_in_project(project, module, field_type, entry_module_name)
                .map_err(|reason| BackendError::Unsupported {
                    target: format!("{}::{name}", module.name),
                    reason,
                    source_path: Some(module.path.clone()),
                    span: module.type_spans.get(name).cloned().map(Box::new),
                })?;
            output.push_str(&format!(
                "{indent}    {field_visibility}{}: {mapped},\n",
                rust_ident(field)
            ));
        }
        output.push_str(&format!("{indent}}}\n\n"));
    }
    if !is_entry_module {
        output.push_str("}\n\n");
    }
    Ok(())
}

fn record_module_name(module: &Module) -> String {
    let encoded_name = module
        .name
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("");
    format!("__agentlang_records_{encoded_name}")
}

fn record_rust_name(module: &Module, record_name: &str, entry_module_name: &str) -> String {
    let record_name = rust_ident(record_name);
    if module.name == entry_module_name {
        record_name
    } else {
        format!("crate::{}::{record_name}", record_module_name(module))
    }
}

struct HostAbiContext<'a> {
    project: &'a Project,
    entry_module: &'a Module,
    signature: &'a Signature,
    entry_name: &'a str,
    entry: &'a FunctionAddress,
    reachable_types: &'a BTreeSet<TypeAddress>,
    nat_needed: bool,
    provider_bindings: &'a ProviderBindings,
    abi_module_name: &'a str,
}

fn emit_host_abi(context: HostAbiContext<'_>, output: &mut String) -> Result<(), BackendError> {
    let HostAbiContext {
        nat_needed,
        abi_module_name,
        ..
    } = context;
    output.push_str(&format!(
        "pub mod {abi_module_name} {{\nuse serde_json::Value;\n"
    ));
    emit_host_wire_support(output);
    if nat_needed {
        emit_host_nat_wire(output);
    }
    emit_host_nominal_wires(&context, output)?;
    emit_host_provider_runtime(output);
    emit_host_provider_wrappers(&context, output)?;
    emit_host_entrypoint(&context, output)?;
    output.push_str("}\n\n");
    Ok(())
}

fn host_abi_module_name(
    project: &Project,
    entry: &FunctionAddress,
    reachable_types: &BTreeSet<TypeAddress>,
) -> String {
    let mut candidate = "__agentlang_host_abi_v1".to_owned();
    let mut suffix = 0_usize;
    loop {
        let function_collision = project
            .modules
            .get(&entry.module_path)
            .is_some_and(|module| {
                module
                    .functions
                    .iter()
                    .any(|signature| rust_ident(&signature.name) == candidate)
            });
        let type_collision = reachable_types.iter().any(|address| {
            address.module_path == entry.module_path && rust_ident(&address.type_name) == candidate
        });
        if !function_collision && !type_collision {
            return candidate;
        }
        suffix += 1;
        candidate = format!("__agentlang_host_abi_v1_{suffix}");
    }
}

fn emit_host_wire_support(output: &mut String) {
    output.push_str(
        r#"trait __AgentLangWire: Sized {
    fn decode_json(value: &Value) -> std::result::Result<Self, String>;
    fn encode_json(&self) -> Value;
}

impl __AgentLangWire for u64 {
    fn decode_json(value: &Value) -> std::result::Result<Self, String> {
        let text = value.as_str().ok_or_else(|| "expected a decimal-string U64".to_owned())?;
        let parsed = text.parse::<u64>().map_err(|_| "U64 is out of range".to_owned())?;
        if parsed.to_string() != text { return Err("U64 is not canonical decimal".to_owned()); }
        Ok(parsed)
    }
    fn encode_json(&self) -> Value { Value::String(self.to_string()) }
}

impl __AgentLangWire for bool {
    fn decode_json(value: &Value) -> std::result::Result<Self, String> {
        value.as_bool().ok_or_else(|| "expected a JSON boolean".to_owned())
    }
    fn encode_json(&self) -> Value { Value::Bool(*self) }
}

impl __AgentLangWire for String {
    fn decode_json(value: &Value) -> std::result::Result<Self, String> {
        value.as_str().map(str::to_owned).ok_or_else(|| "expected a JSON string".to_owned())
    }
    fn encode_json(&self) -> Value { Value::String(self.clone()) }
}

impl __AgentLangWire for () {
    fn decode_json(value: &Value) -> std::result::Result<Self, String> {
        if value.is_null() { Ok(()) } else { Err("expected JSON null".to_owned()) }
    }
    fn encode_json(&self) -> Value { Value::Null }
}

impl<T: __AgentLangWire> __AgentLangWire for Vec<T> {
    fn decode_json(value: &Value) -> std::result::Result<Self, String> {
        value.as_array().ok_or_else(|| "expected a JSON array".to_owned())?
            .iter().map(T::decode_json).collect()
    }
    fn encode_json(&self) -> Value {
        Value::Array(self.iter().map(|item| item.encode_json()).collect())
    }
}

impl<T: __AgentLangWire, E: __AgentLangWire> __AgentLangWire for std::result::Result<T, E> {
    fn decode_json(value: &Value) -> std::result::Result<Self, String> {
        let object = value.as_object().ok_or_else(|| "expected a one-key Result object".to_owned())?;
        if object.len() != 1 { return Err("expected exactly one Result tag".to_owned()); }
        if let Some(payload) = object.get("Ok") { return T::decode_json(payload).map(Ok); }
        if let Some(payload) = object.get("Err") { return E::decode_json(payload).map(Err); }
        Err("unknown Result tag".to_owned())
    }
    fn encode_json(&self) -> Value {
        let mut object = serde_json::Map::new();
        match self {
            Ok(payload) => { object.insert("Ok".to_owned(), payload.encode_json()); }
            Err(payload) => { object.insert("Err".to_owned(), payload.encode_json()); }
        }
        Value::Object(object)
    }
}

"#,
    );
}

fn emit_host_nat_wire(output: &mut String) {
    output.push_str(
        r#"impl __AgentLangWire for super::Nat {
    fn decode_json(value: &Value) -> std::result::Result<Self, String> {
        let text = value.as_str().ok_or_else(|| "expected a decimal-string Nat".to_owned())?;
        if text.is_empty() || (text.len() > 1 && text.starts_with('0')) || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Nat is not canonical decimal".to_owned());
        }
        let mut limbs = vec![0_u32];
        for byte in text.bytes() {
            let mut carry = u64::from(byte - b'0');
            for limb in &mut limbs {
                let product = u64::from(*limb) * 10 + carry;
                *limb = product as u32;
                carry = product >> u32::BITS;
            }
            if carry != 0 { limbs.push(carry as u32); }
        }
        Ok(Self { limbs })
    }
    fn encode_json(&self) -> Value {
        let mut limbs = self.limbs.clone();
        while limbs.len() > 1 && limbs.last() == Some(&0) { limbs.pop(); }
        let mut digits = Vec::new();
        while limbs.iter().any(|limb| *limb != 0) {
            let mut remainder = 0_u64;
            for limb in limbs.iter_mut().rev() {
                let current = (remainder << u32::BITS) | u64::from(*limb);
                *limb = (current / 10) as u32;
                remainder = current % 10;
            }
            digits.push(char::from(b'0' + remainder as u8));
            while limbs.len() > 1 && limbs.last() == Some(&0) { limbs.pop(); }
        }
        if digits.is_empty() { digits.push('0'); }
        digits.reverse();
        Value::String(digits.into_iter().collect())
    }
}

"#,
    );
}

fn emit_host_nominal_wires(
    context: &HostAbiContext<'_>,
    output: &mut String,
) -> Result<(), BackendError> {
    for address in context.reachable_types {
        let Some(module) = context.project.modules.get(&address.module_path) else {
            continue;
        };
        if module.records.contains_key(&address.type_name) {
            emit_host_record_wire(context, address, output)?;
        } else if module.enums.contains_key(&address.type_name) {
            emit_host_enum_wire(context, address, output)?;
        }
    }
    Ok(())
}

fn emit_host_record_wire(
    context: &HostAbiContext<'_>,
    address: &TypeAddress,
    output: &mut String,
) -> Result<(), BackendError> {
    let Some(module) = context.project.modules.get(&address.module_path) else {
        return Ok(());
    };
    let Some(fields) = module.records.get(&address.type_name) else {
        return Ok(());
    };
    let record_name = &address.type_name;
    let record_type = host_wire_type(
        context.project,
        module,
        record_name,
        &context.entry_module.name,
    )
    .map_err(|reason| host_wire_error(module, record_name, reason))?;
    output.push_str(&format!(
        "impl __AgentLangWire for {record_type} {{\n    fn decode_json(value: &Value) -> std::result::Result<Self, String> {{\n        let object = value.as_object().ok_or_else(|| \"expected record object\".to_owned())?;\n        if object.len() != {} {{ return Err(\"record fields do not match the declared shape\".to_owned()); }}\n        Ok(Self {{\n",
        fields.len()
    ));
    for (field_name, field_type) in fields {
        let rust_field = rust_ident(field_name);
        let json_field = serde_json::to_string(field_name).expect("field name JSON encoding");
        let mapped_type = host_wire_type(
            context.project,
            module,
            field_type,
            &context.entry_module.name,
        )
        .map_err(|reason| host_wire_error(module, record_name, reason))?;
        output.push_str(&format!(
            "            {rust_field}: <{mapped_type} as __AgentLangWire>::decode_json(object.get({json_field}).ok_or_else(|| \"missing record field\".to_owned())?)?,\n"
        ));
    }
    output.push_str("        })\n    }\n    fn encode_json(&self) -> Value {\n        let mut object = serde_json::Map::new();\n");
    for (field_name, _) in fields {
        let rust_field = rust_ident(field_name);
        let json_field = serde_json::to_string(field_name).expect("field name JSON encoding");
        output.push_str(&format!(
            "        object.insert({json_field}.to_owned(), self.{rust_field}.encode_json());\n"
        ));
    }
    output.push_str("        Value::Object(object)\n    }\n}\n\n");
    Ok(())
}

fn emit_host_enum_wire(
    context: &HostAbiContext<'_>,
    address: &TypeAddress,
    output: &mut String,
) -> Result<(), BackendError> {
    let Some(module) = context.project.modules.get(&address.module_path) else {
        return Ok(());
    };
    let Some(tags) = module.enums.get(&address.type_name) else {
        return Ok(());
    };
    let enum_name = &address.type_name;
    let enum_type = host_wire_type(
        context.project,
        module,
        enum_name,
        &context.entry_module.name,
    )
    .map_err(|reason| host_wire_error(module, enum_name, reason))?;
    output.push_str(&format!(
        "impl __AgentLangWire for {enum_type} {{\n    fn decode_json(value: &Value) -> std::result::Result<Self, String> {{\n        let object = value.as_object().ok_or_else(|| \"expected enum object\".to_owned())?;\n        if object.len() != 1 {{ return Err(\"expected one enum tag\".to_owned()); }}\n        let tag = object.get(\"tag\").and_then(Value::as_str).ok_or_else(|| \"missing enum tag\".to_owned())?;\n        match tag {{\n"
    ));
    for tag in tags {
        let json_tag = serde_json::to_string(tag).expect("enum tag JSON encoding");
        output.push_str(&format!(
            "            {json_tag} => Ok(Self::{}),\n",
            rust_ident(tag)
        ));
    }
    output.push_str("            _ => Err(\"unknown enum tag\".to_owned()),\n        }\n    }\n    fn encode_json(&self) -> Value {\n        let tag = match self {\n");
    for tag in tags {
        let json_tag = serde_json::to_string(tag).expect("enum tag JSON encoding");
        output.push_str(&format!(
            "            Self::{} => {json_tag},\n",
            rust_ident(tag)
        ));
    }
    output.push_str("        };\n        let mut object = serde_json::Map::new();\n        object.insert(\"tag\".to_owned(), Value::String(tag.to_owned()));\n        Value::Object(object)\n    }\n}\n\n");
    Ok(())
}

fn host_wire_type(
    project: &Project,
    module: &Module,
    type_name: &str,
    entry_module_name: &str,
) -> Result<String, String> {
    if let Some(element_type) = type_name
        .strip_prefix("List<")
        .and_then(|item| item.strip_suffix('>'))
    {
        return Ok(format!(
            "Vec<{}>",
            host_wire_type(project, module, element_type, entry_module_name)?
        ));
    }
    if let Some((ok_type, err_type)) = result_type_arguments(type_name) {
        return Ok(format!(
            "std::result::Result<{}, {}>",
            host_wire_type(project, module, ok_type, entry_module_name)?,
            host_wire_type(project, module, err_type, entry_module_name)?
        ));
    }
    match type_name {
        "U64" => return Ok("u64".into()),
        "Bool" => return Ok("bool".into()),
        "Text" => return Ok("String".into()),
        "Unit" => return Ok("()".into()),
        "Nat" => return Ok("super::Nat".into()),
        _ => {}
    }
    let mapped = rust_type_in_project(project, module, type_name, entry_module_name)?;
    if mapped.starts_with("crate::") {
        Ok(mapped)
    } else {
        Ok(format!("super::{mapped}"))
    }
}

fn host_wire_error(module: &Module, target: &str, reason: String) -> BackendError {
    unsupported_signature(
        module,
        target,
        &format!("host ABI marshalling is unsupported: {reason}"),
    )
}

fn emit_host_provider_wrappers(
    context: &HostAbiContext<'_>,
    output: &mut String,
) -> Result<(), BackendError> {
    for (index, (external, provider)) in context.provider_bindings.native.iter().enumerate() {
        if *provider == NativeProvider::JsonHostCallbackV2 {
            emit_host_provider_wrapper(context, index, external, output)?;
        }
    }
    Ok(())
}

fn emit_host_provider_wrapper(
    context: &HostAbiContext<'_>,
    index: usize,
    external: &FunctionAddress,
    output: &mut String,
) -> Result<(), BackendError> {
    let (module, signature) = find_external_signature(context.project, external)?;
    let parameters = host_provider_parameters(context, module, signature)?;
    let return_type = host_provider_return_type(context, module, signature)?;
    let arguments = host_provider_encoded_arguments(signature);
    let operation = serde_json::to_string(&format_function(external))
        .expect("external operation name is serializable");
    output.push_str(&format!(
        r#"    pub(super) fn __agentlang_external_{index}({parameters}) -> {return_type} {{
        let request = serde_json::json!({{"args":[{arguments}]}});
        let request = serde_json::to_vec(&request).unwrap_or_else(|_| __agentlang_host_abort(6));
        let response = __agentlang_invoke_host_v2({operation}, &request);
        let response = serde_json::from_slice::<Value>(&response).unwrap_or_else(|_| __agentlang_host_abort(6));
        <{return_type} as __AgentLangWire>::decode_json(&response).unwrap_or_else(|_| __agentlang_host_abort(6))
    }}

"#
    ));
    Ok(())
}

fn host_provider_parameters(
    context: &HostAbiContext<'_>,
    module: &Module,
    signature: &Signature,
) -> Result<String, BackendError> {
    signature
        .arg_types
        .iter()
        .enumerate()
        .map(|(argument_index, type_name)| {
            host_wire_type(
                context.project,
                module,
                type_name,
                &context.entry.module_path,
            )
            .map(|rust_type| format!("__agentlang_arg_{argument_index}: {rust_type}"))
            .map_err(|reason| host_wire_error(module, &signature.name, reason))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parameters| parameters.join(", "))
}

fn host_provider_return_type(
    context: &HostAbiContext<'_>,
    module: &Module,
    signature: &Signature,
) -> Result<String, BackendError> {
    host_wire_type(
        context.project,
        module,
        &signature.returns,
        &context.entry.module_path,
    )
    .map_err(|reason| host_wire_error(module, &signature.name, reason))
}

fn host_provider_encoded_arguments(signature: &Signature) -> String {
    (0..signature.arg_types.len())
        .map(|argument_index| format!("__agentlang_arg_{argument_index}.encode_json()"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn emit_host_provider_runtime(output: &mut String) {
    output.push_str(
        r#"use std::cell::RefCell;
use std::ffi::c_void;

pub type AgentLangHostInvokeV2 = unsafe extern "C" fn(
    user_data: *mut c_void,
    operation_ptr: *const u8,
    operation_len: usize,
    request_ptr: *const u8,
    request_len: usize,
    response_ptr: *mut *const u8,
    response_len: *mut usize,
) -> i32;
pub type AgentLangHostReleaseV2 = unsafe extern "C" fn(
    user_data: *mut c_void,
    response_ptr: *const u8,
    response_len: usize,
);

#[repr(C)]
pub struct AgentLangHostApiV2 {
    pub abi_version: u32,
    pub struct_size: usize,
    pub user_data: *mut c_void,
    pub invoke: Option<AgentLangHostInvokeV2>,
    pub release: Option<AgentLangHostReleaseV2>,
}

#[derive(Debug)]
struct __AgentLangHostAbort(i32);

fn __agentlang_host_abort(status: i32) -> ! {
    std::panic::panic_any(__AgentLangHostAbort(status))
}

std::thread_local! {
    static __AGENTLANG_HOST_API_STACK: RefCell<Vec<*const AgentLangHostApiV2>> = const { RefCell::new(Vec::new()) };
}

struct __AgentLangHostApiFrame;

impl __AgentLangHostApiFrame {
    fn enter(api: *const AgentLangHostApiV2) -> Self {
        __AGENTLANG_HOST_API_STACK.with(|stack| stack.borrow_mut().push(api));
        Self
    }
}

impl Drop for __AgentLangHostApiFrame {
    fn drop(&mut self) {
        __AGENTLANG_HOST_API_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

fn __agentlang_invoke_host_v2(operation: &str, request: &[u8]) -> Vec<u8> {
    let api_ptr = __AGENTLANG_HOST_API_STACK.with(|stack| stack.borrow().last().copied())
        .unwrap_or_else(|| __agentlang_host_abort(4));
    if api_ptr.is_null() { __agentlang_host_abort(4); }
    // SAFETY: entrypoint v2 validates the table pointer and keeps its caller-provided table
    // alive until this synchronous frame unwinds. It does not retain this reference.
    let api = unsafe { &*api_ptr };
    let Some(invoke) = api.invoke else { __agentlang_host_abort(4); };
    let Some(release) = api.release else { __agentlang_host_abort(4); };
    let operation = operation.as_bytes();
    let mut response_ptr = std::ptr::null();
    let mut response_len = 0_usize;
    // SAFETY: the host API contract requires the callback to read the operation/request slices
    // only during this call and to write both response out-parameters before returning status 0.
    let status = unsafe {
        invoke(
            api.user_data,
            operation.as_ptr(),
            operation.len(),
            request.as_ptr(),
            request.len(),
            &mut response_ptr,
            &mut response_len,
        )
    };
    match status {
        0 => {}
        1 => __agentlang_host_abort(4),
        _ => __agentlang_host_abort(5),
    }
    if response_ptr.is_null() {
        if response_len != 0 { __agentlang_host_abort(6); }
        return Vec::new();
    }
    if response_len > isize::MAX as usize {
        // SAFETY: a non-null successful response is owned by the host and its matching release
        // callback must be called once even when the supplied length is rejected.
        unsafe { release(api.user_data, response_ptr, response_len); }
        __agentlang_host_abort(6);
    }
    // SAFETY: status 0 transfers a readable response buffer of response_len bytes until release.
    let response = unsafe { std::slice::from_raw_parts(response_ptr, response_len) }.to_vec();
    // SAFETY: this is the single matching release for the successful response buffer.
    unsafe { release(api.user_data, response_ptr, response_len); }
    response
}

"#,
    );
}

fn emit_host_entrypoint(
    context: &HostAbiContext<'_>,
    output: &mut String,
) -> Result<(), BackendError> {
    let signature = context.signature;
    let arguments = (0..signature.arg_types.len())
        .map(|index| format!("__agentlang_arg_{index}"))
        .collect::<Vec<_>>();
    let return_type = host_wire_type(
        context.project,
        context.entry_module,
        &signature.returns,
        &context.entry.module_path,
    )
    .map_err(|reason| host_wire_error(context.entry_module, &signature.name, reason))?;
    output.push_str(&format!(
        "    fn __agentlang_host_call_v1(input: &[u8]) -> std::result::Result<Vec<u8>, i32> {{\n        let request = serde_json::from_slice::<Value>(input).map_err(|_| 1_i32)?;\n        let request = request.as_object().ok_or(1_i32)?;\n        if request.len() != 1 {{ return Err(1); }}\n        let arguments = request.get(\"args\").and_then(Value::as_array).ok_or(1_i32)?;\n        if arguments.len() != {} {{ return Err(1); }}\n",
        signature.arg_types.len()
    ));
    for (index, type_name) in signature.arg_types.iter().enumerate() {
        let mapped = host_wire_type(
            context.project,
            context.entry_module,
            type_name,
            &context.entry.module_path,
        )
        .map_err(|reason| host_wire_error(context.entry_module, &signature.name, reason))?;
        output.push_str(&format!(
            "        let __agentlang_arg_{index} = <{mapped} as __AgentLangWire>::decode_json(&arguments[{index}]).map_err(|_| 1_i32)?;\n"
        ));
    }
    output.push_str(&format!(
        "        let __agentlang_result: {return_type} = super::{}({});\n        serde_json::to_vec(&__agentlang_result.encode_json()).map_err(|_| 3_i32)\n    }}\n\n",
        context.entry_name,
        arguments.join(", ")
    ));
    output.push_str(
        r#"    /// Calls the selected AgentLang entry through the version 1 JSON C ABI.
    ///
    /// # Safety
    /// `input_ptr` must reference `input_len` readable bytes when the length is nonzero;
    /// `output_ptr` must reference `output_capacity` writable bytes when the capacity is nonzero;
    /// `output_len` must be writable and must not overlap either buffer. Input and output
    /// ranges must not overlap. `input_len` must be at most `isize::MAX`. Buffers are not retained.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn agentlang_entrypoint_v1(
        input_ptr: *const u8,
        input_len: usize,
        output_ptr: *mut u8,
        output_capacity: usize,
        output_len: *mut usize,
    ) -> i32 {
        if output_len.is_null() { return 1; }
        unsafe { *output_len = 0; }
        if input_len > isize::MAX as usize
            || (input_len > 0 && input_ptr.is_null())
            || (output_capacity > 0 && output_ptr.is_null())
        {
            return 1;
        }
        let input = if input_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(input_ptr, input_len) }
        };
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| __agentlang_host_call_v1(input))) {
            Ok(Ok(payload)) => {
                unsafe { *output_len = payload.len(); }
                if payload.len() > output_capacity { return 2; }
                if !payload.is_empty() {
                    unsafe { std::ptr::copy_nonoverlapping(payload.as_ptr(), output_ptr, payload.len()); }
                }
                0
            }
            Ok(Err(status)) => status,
            Err(payload) => payload
                .downcast_ref::<__AgentLangHostAbort>()
                .map_or(3, |abort| abort.0),
        }
    }
"#,
    );
    output.push_str(
        r#"    /// Calls the selected AgentLang entry through the version 2 host-callback JSON ABI.
    ///
    /// # Safety
    /// `host_api` must point to a readable `AgentLangHostApiV2` whose callbacks and user data
    /// remain valid for this synchronous call. Its invoke callback must provide a readable
    /// response buffer for status 0 and its release callback must accept that pointer/length.
    /// `input_ptr` and `output_ptr` obey the same buffer rules as entrypoint v1; `output_len`
    /// must be writable and disjoint from both buffers. The table and buffers are not retained.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn agentlang_entrypoint_v2(
        host_api: *const AgentLangHostApiV2,
        input_ptr: *const u8,
        input_len: usize,
        output_ptr: *mut u8,
        output_capacity: usize,
        output_len: *mut usize,
    ) -> i32 {
        if output_len.is_null() { return 1; }
        unsafe { *output_len = 0; }
        if host_api.is_null()
            || input_len > isize::MAX as usize
            || (input_len > 0 && input_ptr.is_null())
            || (output_capacity > 0 && output_ptr.is_null())
        {
            return 1;
        }
        // SAFETY: the caller must provide a readable API table; the version and size are checked
        // before any later field access, and the table remains live for this synchronous call.
        let api = unsafe { &*host_api };
        if api.abi_version != 2
            || api.struct_size < std::mem::size_of::<AgentLangHostApiV2>()
            || api.invoke.is_none()
            || api.release.is_none()
        {
            return 4;
        }
        let input = if input_len == 0 {
            &[]
        } else {
            // SAFETY: the caller guarantees input_ptr references input_len readable bytes.
            unsafe { std::slice::from_raw_parts(input_ptr, input_len) }
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _frame = __AgentLangHostApiFrame::enter(host_api);
            __agentlang_host_call_v1(input)
        }));
        match result {
            Ok(Ok(payload)) => {
                unsafe { *output_len = payload.len(); }
                if payload.len() > output_capacity { return 2; }
                if !payload.is_empty() {
                    // SAFETY: output_ptr is non-null for a nonempty payload and the caller
                    // provides output_capacity writable bytes, which is at least payload.len().
                    unsafe { std::ptr::copy_nonoverlapping(payload.as_ptr(), output_ptr, payload.len()); }
                }
                0
            }
            Ok(Err(status)) => status,
            Err(payload) => payload
                .downcast_ref::<__AgentLangHostAbort>()
                .map_or(3, |abort| abort.0),
        }
    }
"#,
    );
    Ok(())
}

fn host_abi_header() -> &'static str {
    "#ifndef AGENTLANG_ABI_V1_H\n#define AGENTLANG_ABI_V1_H\n#include <stddef.h>\n#include <stdint.h>\n/* Input and output ranges must be valid and disjoint; output_len must be valid and disjoint from both. */\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n#define AGENTLANG_ABI_V1_OK 0\n#define AGENTLANG_ABI_V1_INVALID_INPUT 1\n#define AGENTLANG_ABI_V1_OUTPUT_TOO_SMALL 2\n#define AGENTLANG_ABI_V1_PANIC 3\nint32_t agentlang_entrypoint_v1(const uint8_t *input_ptr, size_t input_len, uint8_t *output_ptr, size_t output_capacity, size_t *output_len);\n#ifdef __cplusplus\n}\n#endif\n#endif\n"
}

fn host_abi_v2_header() -> &'static str {
    "#ifndef AGENTLANG_ABI_V2_H\n#define AGENTLANG_ABI_V2_H\n#include <stddef.h>\n#include <stdint.h>\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n#define AGENTLANG_ABI_V2_OK 0\n#define AGENTLANG_ABI_V2_INVALID_INPUT 1\n#define AGENTLANG_ABI_V2_OUTPUT_TOO_SMALL 2\n#define AGENTLANG_ABI_V2_PANIC 3\n#define AGENTLANG_ABI_V2_HOST_UNAVAILABLE 4\n#define AGENTLANG_ABI_V2_HOST_OUTCOME_UNKNOWN 5\n#define AGENTLANG_ABI_V2_HOST_RESPONSE_INVALID 6\n#define AGENTLANG_HOST_CALLBACK_OK 0\n#define AGENTLANG_HOST_CALLBACK_UNAVAILABLE 1\n#define AGENTLANG_HOST_CALLBACK_OUTCOME_UNKNOWN 2\ntypedef int32_t (*agentlang_host_invoke_v2)(void *user_data, const uint8_t *operation_ptr, size_t operation_len, const uint8_t *request_ptr, size_t request_len, const uint8_t **response_ptr, size_t *response_len);\ntypedef void (*agentlang_host_release_v2)(void *user_data, const uint8_t *response_ptr, size_t response_len);\ntypedef struct agentlang_host_api_v2 { uint32_t abi_version; size_t struct_size; void *user_data; agentlang_host_invoke_v2 invoke; agentlang_host_release_v2 release; } agentlang_host_api_v2;\nint32_t agentlang_entrypoint_v2(const agentlang_host_api_v2 *host_api, const uint8_t *input_ptr, size_t input_len, uint8_t *output_ptr, size_t output_capacity, size_t *output_len);\n#ifdef __cplusplus\n}\n#endif\n#endif\n"
}

fn emit_enums(
    module: &Module,
    entry_module_name: &str,
    reachable_types: &BTreeSet<TypeAddress>,
    output: &mut String,
) {
    if !module
        .enums
        .keys()
        .any(|name| type_is_reachable(reachable_types, &module.name, name))
    {
        return;
    }
    let is_entry_module = module.name == entry_module_name;
    if !is_entry_module {
        output.push_str(&format!("pub mod {} {{\n", enum_module_name(module)));
    }
    let indent = if is_entry_module { "" } else { "    " };
    let visibility = "pub ";
    for (name, tags) in &module.enums {
        if !type_is_reachable(reachable_types, &module.name, name) {
            continue;
        }
        output.push_str(&format!("{indent}#[derive(Clone, Debug, PartialEq, Eq)]\n"));
        output.push_str(&format!(
            "{indent}{visibility}enum {} {{\n",
            rust_ident(name)
        ));
        for tag in tags {
            output.push_str(&format!("{indent}    {},\n", rust_ident(tag)));
        }
        output.push_str(&format!("{indent}}}\n\n"));
    }
    if !is_entry_module {
        output.push_str("}\n\n");
    }
}

fn type_is_reachable(
    reachable_types: &BTreeSet<TypeAddress>,
    module_name: &str,
    type_name: &str,
) -> bool {
    reachable_types.contains(&TypeAddress {
        module_path: module_name.to_owned(),
        type_name: type_name.to_owned(),
    })
}

fn enum_module_name(module: &Module) -> String {
    let encoded_name = module
        .name
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("");
    format!("__agentlang_types_{encoded_name}")
}

fn enum_rust_name(module: &Module, enum_name: &str, entry_module_name: &str) -> String {
    let enum_name = rust_ident(enum_name);
    if module.name == entry_module_name {
        enum_name
    } else {
        format!("crate::{}::{enum_name}", enum_module_name(module))
    }
}

fn node_uses_iterate_while(node: &GraphNode) -> bool {
    node.callee == "core::iterate_while"
        || node
            .argument_calls
            .iter()
            .flatten()
            .any(node_uses_iterate_while)
        || node.nested_calls.iter().any(node_uses_iterate_while)
}

fn needs_iterate_while(project: &Project, reachable: &BTreeSet<FunctionAddress>) -> bool {
    reachable.iter().any(|address| {
        project
            .modules
            .get(&address.module_path)
            .and_then(|module| {
                module
                    .bodies
                    .iter()
                    .find(|body| body.function == address.function)
            })
            .is_some_and(|body| {
                body.nodes
                    .iter()
                    .chain(&body.return_calls)
                    .any(node_uses_iterate_while)
                    || body
                        .return_call
                        .as_ref()
                        .is_some_and(node_uses_iterate_while)
            })
    })
}

const ORDERING_OPERATIONS: [&str; 4] = ["core::gt", "core::ge", "core::lt", "core::le"];

fn node_uses_ordering(node: &GraphNode) -> bool {
    ORDERING_OPERATIONS.contains(&node.callee.as_str())
        || node.arguments.iter().any(|argument| {
            ORDERING_OPERATIONS
                .iter()
                .any(|operation| argument.contains(operation))
        })
        || node.argument_calls.iter().flatten().any(node_uses_ordering)
        || node.nested_calls.iter().any(node_uses_ordering)
}

fn needs_ordering(project: &Project, reachable: &BTreeSet<FunctionAddress>) -> bool {
    reachable.iter().any(|address| {
        project
            .modules
            .get(&address.module_path)
            .is_some_and(|module| {
                module.contracts.iter().any(|contract| {
                    contract.owner == address.function
                        && ORDERING_OPERATIONS
                            .iter()
                            .any(|operation| contract.expression.contains(operation))
                }) || module
                    .bodies
                    .iter()
                    .find(|body| body.function == address.function)
                    .is_some_and(|body| {
                        body.nodes
                            .iter()
                            .chain(&body.return_calls)
                            .any(node_uses_ordering)
                            || body.return_call.as_ref().is_some_and(node_uses_ordering)
                    })
            })
    })
}

fn is_supported_project_type(
    project: &Project,
    module: &Module,
    type_name: &str,
    entry_module_name: &str,
) -> bool {
    rust_type_in_project(project, module, type_name, entry_module_name).is_ok()
}

fn ensure_supported_cross_module_types(
    project: &Project,
    entry: &FunctionAddress,
    reachable: &BTreeSet<FunctionAddress>,
) -> Result<(), BackendError> {
    for address in reachable
        .iter()
        .filter(|address| address.module_path != entry.module_path)
    {
        let module = project.modules.get(&address.module_path).ok_or_else(|| {
            BackendError::EntryNotFound(format!("{}::{}", address.module_path, address.function))
        })?;
        let signature = find_signature(module, address)?;
        if signature
            .arg_types
            .iter()
            .chain(std::iter::once(&signature.returns))
            .any(|type_name| {
                !is_supported_project_type(project, module, type_name, &entry.module_path)
            })
        {
            return Err(unsupported_signature(
                module,
                &signature.name,
                "type is outside the supported cross-module compute subset",
            ));
        }
        let body = find_body(module, address)?;
        if let Some(node) = body.nodes.iter().chain(&body.return_calls).find(|node| {
            !is_supported_project_type(project, module, &node.result_type, &entry.module_path)
        }) {
            return Err(unsupported_span(
                module,
                &signature.name,
                "operation uses a type outside the supported cross-module compute subset",
                Some(node.source_span.clone()),
            ));
        }
    }
    Ok(())
}

fn node_uses_add(node: &GraphNode) -> bool {
    node.callee == "core::add"
        || node
            .arguments
            .iter()
            .any(|argument| argument.contains("core::add"))
        || node.argument_calls.iter().flatten().any(node_uses_add)
        || node.nested_calls.iter().any(node_uses_add)
}

fn needs_add(project: &Project, reachable: &BTreeSet<FunctionAddress>) -> bool {
    reachable.iter().any(|address| {
        project
            .modules
            .get(&address.module_path)
            .and_then(|module| {
                module
                    .bodies
                    .iter()
                    .find(|body| body.function == address.function)
            })
            .is_some_and(|body| {
                body.nodes
                    .iter()
                    .chain(&body.return_calls)
                    .any(node_uses_add)
                    || body.return_call.as_ref().is_some_and(node_uses_add)
            })
    })
}

fn node_uses_sub(node: &GraphNode) -> bool {
    node.callee == "core::sub"
        || node
            .arguments
            .iter()
            .any(|argument| argument.contains("core::sub"))
        || node.argument_calls.iter().flatten().any(node_uses_sub)
        || node.nested_calls.iter().any(node_uses_sub)
}

fn needs_sub(project: &Project, reachable: &BTreeSet<FunctionAddress>) -> bool {
    reachable.iter().any(|address| {
        project
            .modules
            .get(&address.module_path)
            .and_then(|module| {
                module
                    .bodies
                    .iter()
                    .find(|body| body.function == address.function)
            })
            .is_some_and(|body| {
                body.nodes
                    .iter()
                    .chain(&body.return_calls)
                    .any(node_uses_sub)
                    || body.return_call.as_ref().is_some_and(node_uses_sub)
            })
    })
}

fn node_uses_mul(node: &GraphNode) -> bool {
    node.callee == "core::mul"
        || node
            .arguments
            .iter()
            .any(|argument| argument.contains("core::mul"))
        || node.argument_calls.iter().flatten().any(node_uses_mul)
        || node.nested_calls.iter().any(node_uses_mul)
}

fn needs_mul(project: &Project, reachable: &BTreeSet<FunctionAddress>) -> bool {
    reachable.iter().any(|address| {
        project
            .modules
            .get(&address.module_path)
            .and_then(|module| {
                module
                    .bodies
                    .iter()
                    .find(|body| body.function == address.function)
            })
            .is_some_and(|body| {
                body.nodes
                    .iter()
                    .chain(&body.return_calls)
                    .any(node_uses_mul)
                    || body.return_call.as_ref().is_some_and(node_uses_mul)
            })
    })
}

fn node_uses_rem(node: &GraphNode) -> bool {
    node.callee == "core::rem"
        || node
            .arguments
            .iter()
            .any(|argument| argument.contains("core::rem"))
        || node.argument_calls.iter().flatten().any(node_uses_rem)
        || node.nested_calls.iter().any(node_uses_rem)
}

fn needs_rem(project: &Project, reachable: &BTreeSet<FunctionAddress>) -> bool {
    reachable.iter().any(|address| {
        project
            .modules
            .get(&address.module_path)
            .and_then(|module| {
                module
                    .bodies
                    .iter()
                    .find(|body| body.function == address.function)
            })
            .is_some_and(|body| {
                body.nodes
                    .iter()
                    .chain(&body.return_calls)
                    .any(node_uses_rem)
                    || body.return_call.as_ref().is_some_and(node_uses_rem)
            })
    })
}

fn emit_nat(output: &mut String) {
    output.push_str(
        r#"#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nat { limbs: Vec<u32> }

impl From<usize> for Nat {
    fn from(value: usize) -> Self {
        let mut remaining = value as u128;
        let mut limbs = Vec::new();
        while remaining > 0 {
            limbs.push((remaining & u32::MAX as u128) as u32);
            remaining >>= u32::BITS;
        }
        if limbs.is_empty() { limbs.push(0); }
        Self { limbs }
    }
}

"#,
    );
}

fn emit_ordering_support(needs_nat: bool, output: &mut String) {
    output.push_str(
        r#"trait __AgentLangOrdering {
    fn compare(&self, other: &Self) -> std::cmp::Ordering;
}

impl __AgentLangOrdering for u64 {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        std::cmp::Ord::cmp(self, other)
    }
}

fn __agentlang_compare<T: __AgentLangOrdering>(left: &T, right: &T) -> std::cmp::Ordering {
    left.compare(right)
}

"#,
    );
    if needs_nat {
        output.push_str(
            r#"impl __AgentLangOrdering for Nat {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let left_len = self.limbs.iter().rposition(|limb| *limb != 0).map_or(0, |index| index + 1);
        let right_len = other.limbs.iter().rposition(|limb| *limb != 0).map_or(0, |index| index + 1);
        match left_len.cmp(&right_len) {
            std::cmp::Ordering::Equal => {
                for index in (0..left_len).rev() {
                    let ordering = self.limbs[index].cmp(&other.limbs[index]);
                    if ordering != std::cmp::Ordering::Equal {
                        return ordering;
                    }
                }
                std::cmp::Ordering::Equal
            }
            ordering => ordering,
        }
    }
}

"#,
        );
    }
}

fn emit_add_support(needs_nat: bool, output: &mut String) {
    output.push_str(
        r#"trait __AgentLangAdd {
    fn add(&self, other: &Self) -> Self;
}

impl __AgentLangAdd for u64 {
    fn add(&self, other: &Self) -> Self {
        self.checked_add(*other).expect("AgentLang checked addition failed")
    }
}

fn __agentlang_add<T: __AgentLangAdd>(left: &T, right: &T) -> T {
    left.add(right)
}

"#,
    );
    if needs_nat {
        output.push_str(
            r#"impl __AgentLangAdd for Nat {
    fn add(&self, other: &Self) -> Self {
        let length = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(length + 1);
        let mut carry = 0_u64;
        for index in 0..length {
            let left = u64::from(self.limbs.get(index).copied().unwrap_or(0));
            let right = u64::from(other.limbs.get(index).copied().unwrap_or(0));
            let sum = left + right + carry;
            limbs.push(sum as u32);
            carry = sum >> u32::BITS;
        }
        if carry != 0 {
            limbs.push(carry as u32);
        }
        if limbs.is_empty() {
            limbs.push(0);
        }
        Self { limbs }
    }
}

"#,
        );
    }
}

fn emit_sub_support(needs_nat: bool, output: &mut String) {
    output.push_str(
        r#"trait __AgentLangSub {
    fn sub(&self, other: &Self) -> Self;
}

impl __AgentLangSub for u64 {
    fn sub(&self, other: &Self) -> Self {
        self.checked_sub(*other).expect("AgentLang checked subtraction failed")
    }
}

fn __agentlang_sub<T: __AgentLangSub>(left: &T, right: &T) -> T {
    left.sub(right)
}

"#,
    );
    if needs_nat {
        output.push_str(
            r#"impl __AgentLangSub for Nat {
    fn sub(&self, other: &Self) -> Self {
        let length = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(length);
        let mut borrow = 0_u32;
        for index in 0..length {
            let left = self.limbs.get(index).copied().unwrap_or(0);
            let right = other.limbs.get(index).copied().unwrap_or(0);
            let (partial, first_borrow) = left.overflowing_sub(right);
            let (difference, second_borrow) = partial.overflowing_sub(borrow);
            limbs.push(difference);
            borrow = u32::from(first_borrow || second_borrow);
        }
        assert_eq!(borrow, 0, "AgentLang checked subtraction failed");
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        if limbs.is_empty() {
            limbs.push(0);
        }
        Self { limbs }
    }
}

"#,
        );
    }
}

fn emit_mul_support(needs_nat: bool, output: &mut String) {
    output.push_str(
        r#"trait __AgentLangMul {
    fn mul(&self, other: &Self) -> Self;
}

impl __AgentLangMul for u64 {
    fn mul(&self, other: &Self) -> Self {
        self.checked_mul(*other).expect("AgentLang checked multiplication failed")
    }
}

fn __agentlang_mul<T: __AgentLangMul>(left: &T, right: &T) -> T {
    left.mul(right)
}

"#,
    );
    if needs_nat {
        output.push_str(
            r#"impl __AgentLangMul for Nat {
    fn mul(&self, other: &Self) -> Self {
        let mut limbs = vec![0_u32; self.limbs.len() + other.limbs.len()];
        for (left_index, left) in self.limbs.iter().enumerate() {
            let mut carry = 0_u64;
            for (right_index, right) in other.limbs.iter().enumerate() {
                let index = left_index + right_index;
                let product = u64::from(limbs[index])
                    + u64::from(*left) * u64::from(*right)
                    + carry;
                limbs[index] = product as u32;
                carry = product >> u32::BITS;
            }
            let carry_index = left_index + other.limbs.len();
            limbs[carry_index] = carry as u32;
        }
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        if limbs.is_empty() {
            limbs.push(0);
        }
        Self { limbs }
    }
}

"#,
        );
    }
}

fn emit_rem_support(needs_nat: bool, output: &mut String) {
    output.push_str(
        r#"trait __AgentLangRem {
    fn rem(&self, other: &Self) -> Self;
}

impl __AgentLangRem for u64 {
    fn rem(&self, other: &Self) -> Self {
        self.checked_rem(*other).expect("AgentLang checked remainder failed")
    }
}

fn __agentlang_rem<T: __AgentLangRem>(left: &T, right: &T) -> T {
    left.rem(right)
}

"#,
    );
    if needs_nat {
        output.push_str(
            r#"fn __agentlang_nat_ge(left: &Nat, right: &Nat) -> bool {
    if left.limbs.len() != right.limbs.len() {
        return left.limbs.len() > right.limbs.len();
    }
    for (left_limb, right_limb) in left.limbs.iter().rev().zip(right.limbs.iter().rev()) {
        if left_limb != right_limb {
            return left_limb > right_limb;
        }
    }
    true
}

impl __AgentLangRem for Nat {
    fn rem(&self, other: &Self) -> Self {
        assert!(
            other.limbs.iter().any(|limb| *limb != 0),
            "AgentLang checked remainder failed"
        );
        let bit_count = self.limbs.len() * 32;
        let mut remainder = Nat::from(0_usize);
        for bit_index in (0..bit_count).rev() {
            let mut carry = (self.limbs[bit_index / 32] >> (bit_index % 32)) & 1;
            for limb in &mut remainder.limbs {
                let shifted = (u64::from(*limb) << 1) | u64::from(carry);
                *limb = shifted as u32;
                carry = (shifted >> u32::BITS) as u32;
            }
            if carry != 0 {
                remainder.limbs.push(carry);
            }
            if __agentlang_nat_ge(&remainder, other) {
                remainder = __agentlang_sub(&remainder, other);
            }
        }
        remainder
    }
}

"#,
        );
    }
}

fn find_signature<'a>(
    module: &'a Module,
    address: &FunctionAddress,
) -> Result<&'a Signature, BackendError> {
    module
        .functions
        .iter()
        .find(|signature| signature.name == address.function)
        .ok_or_else(|| {
            BackendError::EntryNotFound(format!("{}::{}", address.module_path, address.function))
        })
}

fn find_body<'a>(
    module: &'a Module,
    address: &FunctionAddress,
) -> Result<&'a FunctionBody, BackendError> {
    module
        .bodies
        .iter()
        .find(|body| body.function == address.function)
        .ok_or_else(|| {
            BackendError::EntryNotFound(format!("{}::{}", address.module_path, address.function))
        })
}

fn emit_function(
    context: &LoweringContext<'_>,
    module: &Module,
    signature: &Signature,
    body: &FunctionBody,
    generated_name: &str,
    is_entry: bool,
    output: &mut GeneratedOutput,
) -> Result<(), BackendError> {
    if (!signature.pure || !signature.effects.is_empty()) && !context.host_callbacks_enabled {
        return Err(unsupported_signature(
            module,
            &signature.name,
            "effectful functions are not lowered in this backend slice",
        ));
    }
    if signature.args.len() != signature.arg_types.len() {
        return Err(unsupported_signature(
            module,
            &signature.name,
            "parameter names and types do not match",
        ));
    }
    let parameters = signature
        .args
        .iter()
        .zip(&signature.arg_types)
        .map(|(name, ty)| {
            rust_type_in_project(context.project, module, ty, context.entry_module_name)
                .map(|mapped| format!("{}: {mapped}", rust_ident(name)))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|reason| unsupported_signature(module, &signature.name, &reason))?
        .join(", ");
    let return_type = rust_type_in_project(
        context.project,
        module,
        &signature.returns,
        context.entry_module_name,
    )
    .map_err(|reason| unsupported_signature(module, &signature.name, &reason))?;
    let visibility = if is_entry { "pub " } else { "" };
    output.source.push_str(&format!(
        "{visibility}fn {generated_name}({parameters}) -> {return_type} {{\n"
    ));
    emit_preconditions(context, module, signature, &mut output.source)?;
    for node in ordered_nodes(body).map_err(|reason| unsupported_body(module, body, &reason))? {
        emit_node(context, module, signature, node, output)?;
    }
    let result = lower_expression(
        &body.return_expression,
        context,
        module,
        ExpressionContext::Body,
    )
    .map_err(|reason| {
        unsupported_span(
            module,
            &signature.name,
            &reason,
            Some(body.return_source_span.clone()),
        )
    })?;
    output
        .source
        .push_str(&format!("    let __agentlang_result = {result};\n"));
    emit_postconditions(context, module, signature, &mut output.source)?;
    output.source.push_str("    __agentlang_result\n}\n\n");
    Ok(())
}

fn emit_preconditions(
    context: &LoweringContext<'_>,
    module: &Module,
    signature: &Signature,
    output: &mut String,
) -> Result<(), BackendError> {
    for clause in module
        .contracts
        .iter()
        .filter(|item| item.owner == signature.name && item.kind == ContractKind::Requires)
    {
        let condition = lower_expression(
            &clause.expression,
            context,
            module,
            ExpressionContext::Contract,
        )
        .map_err(|reason| {
            unsupported_span(
                module,
                &signature.name,
                &reason,
                Some(clause.source_span.clone()),
            )
        })?;
        output.push_str(&format!(
            "    assert!({condition}, \"AgentLang precondition failed: {}::{}\");\n",
            module.name, signature.name
        ));
    }
    Ok(())
}

fn emit_postconditions(
    context: &LoweringContext<'_>,
    module: &Module,
    signature: &Signature,
    output: &mut String,
) -> Result<(), BackendError> {
    for clause in module
        .contracts
        .iter()
        .filter(|item| item.owner == signature.name && item.kind == ContractKind::Ensures)
    {
        let condition = lower_expression(
            &clause.expression,
            context,
            module,
            ExpressionContext::Contract,
        )
        .map_err(|reason| {
            unsupported_span(
                module,
                &signature.name,
                &reason,
                Some(clause.source_span.clone()),
            )
        })?;
        output.push_str(&format!(
            "    assert!({condition}, \"AgentLang postcondition failed: {}::{}\");\n",
            module.name, signature.name
        ));
    }
    Ok(())
}

fn emit_node(
    context: &LoweringContext<'_>,
    module: &Module,
    signature: &Signature,
    node: &GraphNode,
    output: &mut GeneratedOutput,
) -> Result<(), BackendError> {
    let expression =
        lower_call(context, module, &node.callee, &node.argument_values).map_err(|reason| {
            unsupported_span(
                module,
                &signature.name,
                &reason,
                Some(node.source_span.clone()),
            )
        })?;
    let generated_line = output.source.lines().count() + 2;
    output.source.push_str(&format!(
        "    // agentlang:{}::{}::{}\n",
        module.name, signature.name, node.id
    ));
    output.source.push_str(&format!(
        "    let {} = {expression};\n",
        rust_ident(&node.id)
    ));
    output.source_map.push(SourceMapEntry {
        generated_line,
        module: module.name.clone(),
        function: signature.name.clone(),
        node_id: node.id.clone(),
        source_path: module.path.clone(),
        source_span: node.source_span.clone(),
    });
    Ok(())
}

fn ordered_nodes(body: &FunctionBody) -> Result<Vec<&GraphNode>, String> {
    let ids = body
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut emitted = BTreeSet::new();
    let mut pending = body.nodes.iter().collect::<Vec<_>>();
    let mut ordered = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let next = pending.iter().position(|node| {
            node_dependencies(node, &ids)
                .iter()
                .all(|dependency| emitted.contains(dependency))
        });
        let Some(index) = next else {
            return Err("node dependencies do not admit a topological order".into());
        };
        let node = pending.remove(index);
        emitted.insert(node.id.as_str());
        ordered.push(node);
    }
    Ok(ordered)
}

fn node_dependencies<'a>(node: &'a GraphNode, node_ids: &BTreeSet<&'a str>) -> BTreeSet<&'a str> {
    let mut dependencies = node
        .after
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    for reference in &node.arguments {
        if let Some(id) = reference.strip_prefix('@')
            && let Some(id) = node_ids.get(id)
        {
            dependencies.insert(*id);
        }
    }
    dependencies
}

fn lower_call(
    context: &LoweringContext<'_>,
    module: &Module,
    callee: &str,
    arguments: &[String],
) -> Result<String, String> {
    let lowered = arguments
        .iter()
        .map(|argument| lower_expression(argument, context, module, ExpressionContext::Body))
        .collect::<Result<Vec<_>, _>>()?;
    if callee.starts_with("core::") {
        return lower_core_call(callee, &lowered);
    }
    if let Some(constructor) = lower_record_constructor(context, module, callee, &lowered)? {
        return Ok(constructor);
    }
    if let Some(constructor) = lower_enum_constructor(context, module, callee, &lowered)? {
        return Ok(constructor);
    }
    if let Some(address) = resolve_function(context.project, module, callee) {
        let name = context.function_names.get(&address).ok_or_else(|| {
            format!("reachable function {callee:?} was not scheduled for lowering")
        })?;
        return Ok(format!(
            "{}({})",
            name,
            clone_arguments(&lowered).join(", ")
        ));
    }
    Err(format!(
        "call target {callee:?} is not in the supported compute subset"
    ))
}

fn nominal_declaration<'a>(
    project: &'a Project,
    current_module: &'a Module,
    type_path: &'a str,
) -> Option<(&'a Module, &'a str)> {
    if let Some((module_name, type_name)) = type_path.rsplit_once("::") {
        project
            .modules
            .get(module_name)
            .map(|type_module| (type_module, type_name))
    } else {
        Some((current_module, type_path))
    }
}

type RecordDeclaration<'a> = (&'a Module, &'a str, &'a [(String, String)]);

fn project_record<'a>(
    project: &'a Project,
    module: &'a Module,
    type_path: &'a str,
) -> Option<RecordDeclaration<'a>> {
    let (type_module, type_name) = nominal_declaration(project, module, type_path)?;
    type_module
        .records
        .get(type_name)
        .map(|fields| (type_module, type_name, fields.as_slice()))
}

fn project_enum<'a>(
    project: &'a Project,
    module: &'a Module,
    type_path: &'a str,
) -> Option<(&'a Module, &'a str, &'a BTreeSet<String>)> {
    let (type_module, type_name) = nominal_declaration(project, module, type_path)?;
    type_module
        .enums
        .get(type_name)
        .map(|tags| (type_module, type_name, tags))
}

fn lower_record_constructor(
    context: &LoweringContext<'_>,
    module: &Module,
    callee: &str,
    arguments: &[String],
) -> Result<Option<String>, String> {
    let Some((type_module, type_name, fields)) = project_record(context.project, module, callee)
    else {
        return Ok(None);
    };
    if fields.len() != arguments.len() {
        return Err(format!(
            "record constructor {callee} has the wrong argument count"
        ));
    }
    let fields = fields
        .iter()
        .zip(clone_arguments(arguments))
        .map(|((name, _), argument)| format!("{}: {argument}", rust_ident(name)))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(Some(format!(
        "{} {{ {fields} }}",
        record_rust_name(type_module, type_name, context.entry_module_name)
    )))
}

fn lower_enum_constructor(
    context: &LoweringContext<'_>,
    module: &Module,
    callee: &str,
    arguments: &[String],
) -> Result<Option<String>, String> {
    let Some((enum_path, tag)) = callee.rsplit_once("::") else {
        return Ok(None);
    };
    let Some((type_module, enum_name, tags)) = project_enum(context.project, module, enum_path)
    else {
        return Ok(None);
    };
    if !arguments.is_empty() {
        return Err(format!(
            "enum constructor {callee} does not accept payload values"
        ));
    }
    if !tags.contains(tag) {
        return Err(format!("unknown enum tag {callee}"));
    }
    Ok(Some(format!(
        "{}::{}",
        enum_rust_name(type_module, enum_name, context.entry_module_name),
        rust_ident(tag)
    )))
}

fn is_project_nominal_constructor(project: &Project, module: &Module, callee: &str) -> bool {
    project_record(project, module, callee).is_some()
        || callee
            .rsplit_once("::")
            .is_some_and(|(enum_path, _)| project_enum(project, module, enum_path).is_some())
}

fn clone_arguments(arguments: &[String]) -> Vec<String> {
    arguments
        .iter()
        .map(|argument| format!("({argument}).clone()"))
        .collect()
}

fn lower_core_call(callee: &str, arguments: &[String]) -> Result<String, String> {
    let binary = match callee {
        "core::eq" => Some("=="),
        "core::and" => Some("&&"),
        "core::or" => Some("||"),
        "core::implies" => Some("||"),
        _ => None,
    };
    if let Some(operator) = binary {
        return binary_expression(callee, arguments, operator);
    }
    match callee {
        "core::gt" => ordering_expression(callee, arguments, "Greater", false),
        "core::ge" => ordering_expression(callee, arguments, "Less", true),
        "core::lt" => ordering_expression(callee, arguments, "Less", false),
        "core::le" => ordering_expression(callee, arguments, "Greater", true),
        "core::not" => unary_expression(callee, arguments, "!"),
        "core::add" => add_expression(arguments),
        "core::sub" => subtract_expression(arguments),
        "core::mul" => multiply_expression(arguments),
        "core::rem" => remainder_expression(arguments),
        "core::checked_add" => checked_result_binary(callee, arguments, "checked_add"),
        "core::checked_sub" => checked_result_binary(callee, arguments, "checked_sub"),
        "core::checked_mul" => checked_result_binary(callee, arguments, "checked_mul"),
        "core::fold" => fold_expression(arguments),
        "core::filter" => filter_expression(arguments),
        "core::map" => map_expression(arguments),
        "core::len" => len_expression(arguments),
        "core::choose" => choose_expression(arguments),
        "core::ok" => result_injection(callee, "Ok", arguments),
        "core::err" => result_injection(callee, "Err", arguments),
        "core::case_result" => case_result_expression(arguments),
        "core::iterate_while" => iterate_while_expression(arguments),
        _ => Err(format!("unsupported core operation {callee}")),
    }
}

fn add_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::add", arguments, 2)?;
    Ok(format!(
        "__agentlang_add(&({}), &({}))",
        arguments[0], arguments[1]
    ))
}

fn subtract_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::sub", arguments, 2)?;
    Ok(format!(
        "__agentlang_sub(&({}), &({}))",
        arguments[0], arguments[1]
    ))
}

fn multiply_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::mul", arguments, 2)?;
    Ok(format!(
        "__agentlang_mul(&({}), &({}))",
        arguments[0], arguments[1]
    ))
}

fn remainder_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::rem", arguments, 2)?;
    Ok(format!(
        "__agentlang_rem(&({}), &({}))",
        arguments[0], arguments[1]
    ))
}

fn binary_expression(callee: &str, arguments: &[String], operator: &str) -> Result<String, String> {
    require_argument_count(callee, arguments, 2)?;
    let left = "__agentlang_left_operand";
    let right = "__agentlang_right_operand";
    let expression = match callee {
        "core::and" => format!("{left} && {right}"),
        "core::or" => format!("{left} || {right}"),
        "core::implies" => format!("!{left} || {right}"),
        _ => return Ok(format!("({}) {operator} ({})", arguments[0], arguments[1])),
    };
    Ok(format!(
        "{{ let ({left}, {right}) = ({}, {}); {expression} }}",
        arguments[0], arguments[1]
    ))
}

fn unary_expression(callee: &str, arguments: &[String], operator: &str) -> Result<String, String> {
    require_argument_count(callee, arguments, 1)?;
    Ok(format!("{operator}({})", arguments[0]))
}

fn checked_result_binary(
    callee: &str,
    arguments: &[String],
    method: &str,
) -> Result<String, String> {
    require_argument_count(callee, arguments, 2)?;
    Ok(format!(
        "({}).{method}({}).ok_or(())",
        arguments[0], arguments[1]
    ))
}

fn len_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::len", arguments, 1)?;
    Ok(format!("Nat::from(({}).len())", arguments[0]))
}

fn filter_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::filter", arguments, 2)?;
    Ok(format!(
        "{{ let mut __agentlang_selected = Vec::new(); for __agentlang_element in (&({})).iter() {{ if {}(__agentlang_element.clone()) {{ __agentlang_selected.push(__agentlang_element.clone()); }} }} __agentlang_selected }}",
        arguments[0], arguments[1]
    ))
}

fn map_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::map", arguments, 2)?;
    Ok(format!(
        "{{ let mut __agentlang_mapped = Vec::new(); for __agentlang_element in (&({})).iter() {{ __agentlang_mapped.push({}(__agentlang_element.clone())); }} __agentlang_mapped }}",
        arguments[0], arguments[1]
    ))
}

fn fold_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::fold", arguments, 3)?;
    Ok(format!(
        "{{ let mut __agentlang_accumulator = ({}).clone(); for __agentlang_element in (&({})).iter() {{ __agentlang_accumulator = {}(__agentlang_accumulator, __agentlang_element.clone()); }} __agentlang_accumulator }}",
        arguments[1], arguments[0], arguments[2]
    ))
}

fn choose_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::choose", arguments, 4)?;
    Ok(format!(
        "if {} {{ {}(({}).clone()) }} else {{ {}(({}).clone()) }}",
        arguments[0], arguments[2], arguments[1], arguments[3], arguments[1]
    ))
}

fn result_injection(callee: &str, variant: &str, arguments: &[String]) -> Result<String, String> {
    require_argument_count(callee, arguments, 1)?;
    Ok(format!("{variant}(({}).clone())", arguments[0]))
}

fn case_result_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::case_result", arguments, 3)?;
    Ok(format!(
        "match ({}).clone() {{ Ok(__agentlang_result_value) => {}(__agentlang_result_value), Err(__agentlang_error_value) => {}(__agentlang_error_value) }}",
        arguments[0], arguments[1], arguments[2]
    ))
}

fn iterate_while_expression(arguments: &[String]) -> Result<String, String> {
    require_argument_count("core::iterate_while", arguments, 3)?;
    Ok(format!(
        "iterate_while({}, {}, ({}).clone())",
        arguments[0], arguments[1], arguments[2]
    ))
}

fn ordering_expression(
    callee: &str,
    arguments: &[String],
    ordering: &str,
    inclusive: bool,
) -> Result<String, String> {
    require_argument_count(callee, arguments, 2)?;
    let comparison = format!(
        "__agentlang_compare(&({}), &({}))",
        arguments[0], arguments[1]
    );
    let operator = if inclusive { "!=" } else { "==" };
    Ok(format!(
        "{comparison} {operator} std::cmp::Ordering::{ordering}"
    ))
}

fn require_argument_count(
    callee: &str,
    arguments: &[String],
    expected: usize,
) -> Result<(), String> {
    if arguments.len() == expected {
        Ok(())
    } else {
        Err(format!(
            "{callee} expects {expected} arguments, received {}",
            arguments.len()
        ))
    }
}

fn lower_expression(
    source: &str,
    lowering: &LoweringContext<'_>,
    module: &Module,
    context: ExpressionContext,
) -> Result<String, String> {
    let expression = trim_outer_parentheses(source.trim());
    if let Some((callee, arguments)) = call_expression(expression) {
        let arguments = split_arguments(arguments)
            .into_iter()
            .map(|argument| lower_expression(argument, lowering, module, context))
            .collect::<Result<Vec<_>, _>>()?;
        if callee.starts_with("core::") {
            return lower_core_call(callee, &arguments);
        }
        if is_project_nominal_constructor(lowering.project, module, callee) {
            return lower_call(
                lowering,
                module,
                callee,
                &split_arguments(expression_arguments(expression))
                    .iter()
                    .map(|part| part.to_string())
                    .collect::<Vec<_>>(),
            );
        }
        if let Some(address) = resolve_function(lowering.project, module, callee) {
            let name = lowering.function_names.get(&address).ok_or_else(|| {
                format!("reachable function {callee:?} was not scheduled for lowering")
            })?;
            return Ok(format!(
                "{}({})",
                name,
                clone_arguments(&arguments).join(", ")
            ));
        }
        return Err(format!("unsupported expression call {callee}"));
    }
    lower_value(source, lowering, module, context)
}

fn expression_arguments(expression: &str) -> &str {
    let open = expression.find('(').unwrap_or(expression.len());
    expression
        .get(open + 1..expression.len().saturating_sub(1))
        .unwrap_or("")
}

fn call_expression(expression: &str) -> Option<(&str, &str)> {
    let open = expression.find('(')?;
    if !expression.ends_with(')') || open == 0 {
        return None;
    }
    Some((
        expression[..open].trim(),
        &expression[open + 1..expression.len() - 1],
    ))
}

fn split_arguments(source: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    for (index, character) in source.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                segments.push(source[start..index].trim());
                start = index + character.len_utf8();
            }
            _ => {}
        }
    }
    if start < source.len() {
        segments.push(source[start..].trim());
    }
    segments
}

fn trim_outer_parentheses(mut expression: &str) -> &str {
    while expression.starts_with('(') && expression.ends_with(')') {
        expression = expression[1..expression.len() - 1].trim();
    }
    expression
}

fn nat_limbs_from_decimal(digits: &str) -> Result<Vec<u32>, String> {
    if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return Err(format!("invalid Nat digits {digits:?}"));
    }
    let mut limbs = vec![0_u32];
    for digit in digits.bytes() {
        let mut carry = u64::from(digit - b'0');
        for limb in &mut limbs {
            let accumulated = u64::from(*limb) * 10 + carry;
            *limb = accumulated as u32;
            carry = accumulated >> u32::BITS;
        }
        if carry != 0 {
            limbs.push(carry as u32);
        }
    }
    Ok(limbs)
}

fn is_nat_literal(expression: &str) -> bool {
    expression.strip_suffix('n').is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit())
    })
}

fn lower_nat_literal(literal: &str) -> Result<String, String> {
    let digits = literal
        .strip_suffix('n')
        .ok_or_else(|| format!("invalid Nat literal {literal:?}"))?;
    let limbs = nat_limbs_from_decimal(digits)?;
    let rust_limbs = limbs
        .iter()
        .map(|limb| format!("{limb}u32"))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!("Nat {{ limbs: vec![{rust_limbs}] }}"))
}

fn lower_value(
    expression: &str,
    lowering: &LoweringContext<'_>,
    module: &Module,
    context: ExpressionContext,
) -> Result<String, String> {
    let value = expression.trim().trim_start_matches('&');
    if let Some(reference) = value.strip_prefix('@') {
        return Ok(reference
            .split('.')
            .map(rust_ident)
            .collect::<Vec<_>>()
            .join("."));
    }
    if matches!(context, ExpressionContext::Contract) {
        if value == "result" {
            return Ok("__agentlang_result".into());
        }
        if let Some(field_path) = value.strip_prefix("result.") {
            return Ok(format!(
                "__agentlang_result.{}",
                field_path
                    .split('.')
                    .map(rust_ident)
                    .collect::<Vec<_>>()
                    .join(".")
            ));
        }
    }
    if is_nat_literal(value) {
        return lower_nat_literal(value);
    }
    if value == "true" || value == "false" || value.ends_with("u64") {
        return Ok(value.into());
    }
    if let Some(address) = resolve_function(lowering.project, module, value) {
        return lowering
            .function_names
            .get(&address)
            .cloned()
            .ok_or_else(|| format!("reachable function {value:?} was not scheduled for lowering"));
    }
    if is_rust_path(value) {
        return Ok(value
            .split("::")
            .map(|segment| {
                segment
                    .split('.')
                    .map(rust_ident)
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .collect::<Vec<_>>()
            .join("::"));
    }
    Err(format!("unsupported value expression {expression:?}"))
}

fn is_rust_path(value: &str) -> bool {
    !value.is_empty()
        && value.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
        })
}

fn rust_type_in_project(
    project: &Project,
    module: &Module,
    type_name: &str,
    entry_module_name: &str,
) -> Result<String, String> {
    if let Some(element_type) = type_name
        .strip_prefix("List<")
        .and_then(|item| item.strip_suffix('>'))
    {
        return Ok(format!(
            "Vec<{}>",
            rust_type_in_project(project, module, element_type, entry_module_name)?
        ));
    }
    if let Some((success_type, error_type)) = result_type_arguments(type_name) {
        return Ok(format!(
            "Result<{}, {}>",
            rust_type_in_project(project, module, success_type, entry_module_name)?,
            rust_type_in_project(project, module, error_type, entry_module_name)?
        ));
    }
    if type_name == "Nat" && module.name != entry_module_name {
        return Ok("crate::Nat".into());
    }
    let qualified_nominal = type_name
        .rsplit_once("::")
        .and_then(|(module_name, nominal_name)| {
            project
                .modules
                .get(module_name)
                .map(|type_module| (type_module, nominal_name))
        });
    if let Some((type_module, nominal_name)) = qualified_nominal {
        if type_module.records.contains_key(nominal_name) {
            return Ok(record_rust_name(
                type_module,
                nominal_name,
                entry_module_name,
            ));
        }
        if type_module.enums.contains_key(nominal_name) {
            return Ok(enum_rust_name(type_module, nominal_name, entry_module_name));
        }
    }
    rust_type(module, type_name, entry_module_name)
}

fn rust_type(module: &Module, type_name: &str, entry_module_name: &str) -> Result<String, String> {
    match type_name {
        "U64" => Ok("u64".into()),
        "Bool" => Ok("bool".into()),
        "Text" => Ok("String".into()),
        "Unit" => Ok("()".into()),
        "Nat" => Ok("Nat".into()),
        other if module.records.contains_key(other) => {
            Ok(record_rust_name(module, other, entry_module_name))
        }
        other
            if let Some(element_type) = other
                .strip_prefix("List<")
                .and_then(|item| item.strip_suffix('>')) =>
        {
            Ok(format!(
                "Vec<{}>",
                rust_type(module, element_type, entry_module_name)?
            ))
        }
        other if let Some((success_type, error_type)) = result_type_arguments(other) => {
            Ok(format!(
                "Result<{}, {}>",
                rust_type(module, success_type, entry_module_name)?,
                rust_type(module, error_type, entry_module_name)?
            ))
        }
        other if module.enums.contains_key(other) => {
            Ok(enum_rust_name(module, other, entry_module_name))
        }
        other => Err(format!(
            "type {other:?} is not in the supported compute subset"
        )),
    }
}

fn result_type_arguments(type_name: &str) -> Option<(&str, &str)> {
    let inner = type_name.strip_prefix("Result<")?.strip_suffix('>')?;
    let mut depth = 0_usize;
    let mut separator = None;
    for (index, character) in inner.char_indices() {
        match character {
            '<' => depth += 1,
            '>' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            ',' if depth == 0 && separator.is_some() => return None,
            ',' if depth == 0 => separator = Some(index),
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let separator = separator?;
    let success_type = inner[..separator].trim();
    let error_type = inner[separator + 1..].trim();
    (!success_type.is_empty() && !error_type.is_empty()).then_some((success_type, error_type))
}

fn rust_ident(name: &str) -> String {
    match name {
        "as" | "async" | "await" | "break" | "const" | "continue" | "crate" | "dyn" | "else"
        | "enum" | "extern" | "false" | "final" | "fn" | "for" | "if" | "impl" | "in" | "let"
        | "loop" | "match" | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "self"
        | "static" | "struct" | "super" | "trait" | "true" | "type" | "unsafe" | "use"
        | "where" | "while" | "yield" => {
            format!("r#{name}")
        }
        _ => name.to_owned(),
    }
}

fn unsupported_signature(module: &Module, function: &str, reason: &str) -> BackendError {
    let span = module
        .functions
        .iter()
        .chain(&module.external)
        .find(|signature| signature.name == function)
        .map(|signature| signature.source_span.clone());
    unsupported_span(module, function, reason, span)
}

fn unsupported_body(module: &Module, body: &FunctionBody, reason: &str) -> BackendError {
    unsupported_span(
        module,
        &body.function,
        reason,
        Some(body.source_span.clone()),
    )
}

fn unsupported_span(
    module: &Module,
    function: &str,
    reason: &str,
    span: Option<SourceSpan>,
) -> BackendError {
    BackendError::Unsupported {
        target: format!("{}::{function}", module.name),
        reason: reason.to_owned(),
        source_path: Some(module.path.clone()),
        span: span.map(Box::new),
    }
}

fn generated_manifest() -> String {
    "[package]\nname = \"agentlang-generated\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\npath = \"src/lib.rs\"\ncrate-type = [\"rlib\", \"cdylib\"]\n\n[dependencies]\nserde_json = \"1\"\n".into()
}
