use std::path::Path;
use std::process::ExitCode;

mod patch_transaction;

const HELP: &str = "AgentLang 0.1 development tool\nUsage: al <command>\nCommands:\n  modules [PATH]  List modules in an AgentLang project\n  check [PATH]    Check an AgentLang project\n  revisions [--json] [PATH]  Print project-aware semantic revisions\n  patch --dry-run|--stage --old OLD --new NEW [--base-revision REV] [PATH]\n  patch --publish STAGE_ID [--allow-protected] [PATH]\n  patch --recover [--json] [PATH]\n  callers [PATH] MODULE::FUNCTION  List direct call sites\n  impact [PATH] MODULE::FUNCTION   List transitive dependents\n  describe [PATH] MODULE::FUNCTION  Show a function and its nodes\n  graph [PATH] [MODULE::FUNCTION]   Show project or function graph edges\n  notes check [--strict] [PATH]   Validate human notes\n  view --export PATH OUTPUT       Export a local graph page\nOptions:\n  --json       Print JSON\n";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        eprint!("{HELP}");
        return ExitCode::from(2);
    };
    if command == "--help" || command == "-h" {
        print!("{HELP}");
        ExitCode::SUCCESS
    } else if command == "--version" || command == "-V" {
        println!("al {}", env!("CARGO_PKG_VERSION"));
        ExitCode::SUCCESS
    } else if command == "view" {
        run_view(args.collect())
    } else if command == "revisions" {
        run_revisions(args.collect())
    } else if command == "patch" {
        run_patch(args.collect())
    } else if command == "notes" {
        run_notes(args.collect())
    } else if matches!(
        command.as_str(),
        "callers" | "impact" | "describe" | "graph"
    ) {
        run_query(&command, args.collect())
    } else if command == "modules" || command == "check" {
        run(command, args.collect())
    } else {
        eprintln!("unknown command {command:?}");
        print!("{HELP}");
        ExitCode::from(2)
    }
}

fn run(command: String, args: Vec<String>) -> ExitCode {
    let mut json = false;
    let mut path = ".".to_string();
    for arg in args {
        if arg == "--json" {
            json = true;
        } else if !arg.starts_with("--") {
            path = arg;
        } else {
            eprintln!("unknown option {arg:?}");
            return ExitCode::from(2);
        }
    }
    let result = al_core::load_project(Path::new(&path));
    match result {
        Ok(project) => {
            if command == "check" {
                // Static checks cover only part of the 0.1 semantics; do not imply a complete type checker.
                if json {
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema":1,"level":"partial-semantic","valid":true,"language":project.language,"modules":project.modules.len(),"entry":project.entry})).unwrap());
                } else {
                    println!(
                        "ok: partial semantic checks only; full validation is not implemented ({} module(s))",
                        project.modules.len()
                    );
                }
                ExitCode::SUCCESS
            } else {
                if json {
                    let map = project
                        .modules
                        .iter()
                        .map(|(name, m)| {
                            (
                                name.clone(),
                                serde_json::json!(m.path.file_name().unwrap().to_string_lossy()),
                            )
                        })
                        .collect::<serde_json::Map<_, _>>();
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema":1,"language":project.language,"entry":project.entry,"modules":map})).unwrap());
                } else {
                    for (name, module) in &project.modules {
                        println!(
                            "{name} ({}) functions={:?}",
                            module.path.display(),
                            module
                                .functions
                                .iter()
                                .map(|f| f.name.as_str())
                                .collect::<Vec<_>>()
                        );
                    }
                }
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            eprintln!("{error}");
            if command == "check" {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "schema": 1,
                            "level": "partial-semantic",
                            "valid": false,
                            "error": error.to_string(),
                            "diagnostic": error.diagnostic().map(diagnostic_json),
                        }))
                        .unwrap()
                    );
                } else {
                    eprintln!("partial-semantic check failed; not complete validation");
                }
            }
            ExitCode::FAILURE
        }
    }
}

fn diagnostic_json(diagnostic: &al_core::Diagnostic) -> serde_json::Value {
    let location_json = |location: &al_core::DiagnosticLocation| {
        serde_json::json!({
            "path": location.path.display().to_string(),
            "span": {
                "byte_start": location.span.byte_start,
                "byte_end": location.span.byte_end,
                "line_start": location.span.line_start,
                "column_start": location.span.column_start,
                "line_end": location.span.line_end,
                "column_end": location.span.column_end,
            }
        })
    };
    serde_json::json!({
        "reason_code": diagnostic.reason_code,
        "message": diagnostic.message,
        "primary": location_json(&diagnostic.primary),
        "symbol_path": diagnostic.symbol_path,
        "node_id": diagnostic.node_id,
        "related": diagnostic.related.iter().map(location_json).collect::<Vec<_>>(),
    })
}

fn run_query(command: &str, args: Vec<String>) -> ExitCode {
    let mut json = false;
    let mut positional = Vec::new();
    for arg in args {
        if arg == "--json" {
            json = true;
        } else if arg.starts_with("--") {
            eprintln!("unknown option {arg:?}");
            return ExitCode::from(2);
        } else {
            positional.push(arg);
        }
    }
    if positional.len() != 2 && !(command == "graph" && positional.len() == 1) {
        eprintln!("usage: al {command} [--json] PATH [MODULE::FUNCTION]");
        return ExitCode::from(2);
    }
    let project = match al_core::load_project(Path::new(&positional[0])) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if command == "graph" && positional.len() == 1 {
        let graphs = project
            .modules
            .values()
            .flat_map(|module| {
                module.bodies.iter().map(move |body| {
                    let target = format!("{}::{}", module.name, body.function);
                    graph_json(body, &target)
                })
            })
            .collect::<Vec<_>>();
        if json {
            let externals = project
                .modules
                .values()
                .flat_map(|module| {
                    module.external.iter().map(move |signature| {
                        serde_json::json!({
                            "target":format!("{}::{}", module.name, signature.name),
                            "arg_types":signature.arg_types, "returns":signature.returns,
                            "effects":signature.effects
                        })
                    })
                })
                .collect::<Vec<_>>();
            println!(
                "{}",
                serde_json::json!({"schema":1,"graphs":graphs,"externals":externals})
            );
        } else {
            for graph in &graphs {
                println!(
                    "{}",
                    graph["target"].as_str().expect("graph target is text")
                );
            }
        }
        return ExitCode::SUCCESS;
    }
    let target = &positional[1];
    let known = target
        .rsplit_once("::")
        .is_some_and(|(module_name, function)| {
            project.modules.get(module_name).is_some_and(|module| {
                module
                    .functions
                    .iter()
                    .chain(&module.external)
                    .any(|signature| signature.name == function)
            })
        });
    if !known {
        eprintln!("unknown function {target:?}");
        return ExitCode::FAILURE;
    }
    if command == "graph" {
        let (module_name, function) = target.rsplit_once("::").expect("target was validated");
        let Some(body) = project.modules[module_name]
            .bodies
            .iter()
            .find(|body| body.function == function)
        else {
            eprintln!("external function {target:?} has no graph body");
            return ExitCode::FAILURE;
        };
        let edges = al_core::function_edges(body);
        if json {
            println!("{}", graph_json(body, target));
        } else {
            println!("{target}:");
            for edge in edges {
                println!("  {} -{}-> {}", edge.from, edge.kind, edge.to);
            }
        }
        return ExitCode::SUCCESS;
    }
    if command == "describe" {
        let (module_name, function) = target.rsplit_once("::").expect("target was validated");
        let module = &project.modules[module_name];
        let signature = module
            .functions
            .iter()
            .chain(&module.external)
            .find(|signature| signature.name == function)
            .expect("target was validated");
        let nodes = module
            .bodies
            .iter()
            .find(|body| body.function == function)
            .map(|body| body.nodes.as_slice())
            .unwrap_or(&[]);
        if json {
            let nodes = nodes
                .iter()
                .map(|node| {
                    serde_json::json!({
                        "id":node.id,"callee":node.callee,"callbacks":node.callbacks,
                        "arguments":node.argument_values,"after":node.after,
                        "type":node.result_type,"line":node.line
                    })
                })
                .collect::<Vec<_>>();
            println!(
                "{}",
                serde_json::json!({"schema":1,"target":target,
                "signature":{"args":signature.args,"arg_types":signature.arg_types,
                    "returns":signature.returns,"effects":signature.effects},
                "nodes":nodes})
            );
        } else {
            println!(
                "{target}({:?}) -> {} effects={:?}",
                signature.arg_types, signature.returns, signature.effects
            );
            for node in nodes {
                println!(
                    "  @{}: {} = {} [{}]",
                    node.id, node.result_type, node.callee, node.line
                );
            }
        }
        return ExitCode::SUCCESS;
    }
    if command == "impact" {
        let affected = al_core::impact(&project, target);
        if json {
            println!(
                "{}",
                serde_json::json!({"schema":1,"target":target,"affected":affected})
            );
        } else {
            for function in affected {
                println!("{function}");
            }
        }
        return ExitCode::SUCCESS;
    }
    let sites = al_core::callers(&project, target);
    if json {
        let sites = sites
            .iter()
            .map(|site| {
                serde_json::json!({
                    "module": site.module,
                    "function": site.function,
                    "node": site.node,
                    "line": site.line,
                    "callback": site.callback,
                })
            })
            .collect::<Vec<_>>();
        println!(
            "{}",
            serde_json::json!({"schema":1,"target":target,"sites":sites})
        );
    } else {
        for site in sites {
            println!(
                "{}::{} @{}:{}{}",
                site.module,
                site.function,
                site.node,
                site.line,
                if site.callback { " (callback)" } else { "" }
            );
        }
    }
    ExitCode::SUCCESS
}

fn graph_json(body: &al_core::FunctionBody, target: &str) -> serde_json::Value {
    let nodes = body
        .nodes
        .iter()
        .map(|node| {
            serde_json::json!({
                "id":node.id, "callee":node.callee, "callbacks":node.callbacks,
                "arguments":node.argument_values, "type":node.result_type, "line":node.line
            })
        })
        .collect::<Vec<_>>();
    let edges = al_core::function_edges(body)
        .iter()
        .map(|edge| {
            serde_json::json!({
                "from":edge.from, "to":edge.to, "kind":edge.kind
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({"schema":1,"target":target,"nodes":nodes,"edges":edges,"return":body.return_expression})
}

fn run_notes(args: Vec<String>) -> ExitCode {
    if args.first().is_none_or(|subcommand| subcommand != "check") {
        eprintln!("usage: al notes check [--strict] [--json] [PATH]");
        return ExitCode::from(2);
    }
    let mut strict = false;
    let mut json = false;
    let mut path = None;
    for arg in args.into_iter().skip(1) {
        match arg.as_str() {
            "--strict" => strict = true,
            "--json" => json = true,
            _ if !arg.starts_with('-') && path.is_none() => path = Some(arg),
            _ => {
                eprintln!("unknown or duplicate notes argument {arg:?}");
                return ExitCode::from(2);
            }
        }
    }
    let source = path.unwrap_or_else(|| ".".to_owned());
    let project = match al_core::load_project(Path::new(&source)) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let notes = match al_hum::load_notes(&project) {
        Ok(notes) => notes,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let warnings = al_hum::validate_notes(&project, &notes);
    if json {
        println!(
            "{}",
            serde_json::json!({"schema":1,"notes":notes.len(),"warnings":warnings})
        );
    } else {
        for warning in &warnings {
            eprintln!("{warning}");
        }
        println!(
            "checked {} note(s), {} warning(s)",
            notes.len(),
            warnings.len()
        );
    }
    if strict && !warnings.is_empty() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_view(args: Vec<String>) -> ExitCode {
    if args.len() != 3 || args[0] != "--export" {
        eprintln!("usage: al view --export PATH OUTPUT");
        return ExitCode::from(2);
    }
    let project = match al_core::load_project(Path::new(&args[1])) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let notes = match al_hum::load_notes(&project) {
        Ok(notes) => notes,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let page = al_view::render(&project, &notes);
    if let Err(error) = std::fs::write(&args[2], page) {
        eprintln!("cannot export view: {error}");
        return ExitCode::FAILURE;
    }
    println!(
        "exported {} module(s) to {}",
        project.modules.len(),
        args[2]
    );
    ExitCode::SUCCESS
}

fn run_revisions(args: Vec<String>) -> ExitCode {
    let mut json = false;
    let mut path = ".".to_string();
    for arg in args {
        if arg == "--json" {
            json = true;
        } else if !arg.starts_with("--") {
            path = arg;
        } else {
            eprintln!("unknown option {arg:?}");
            return ExitCode::from(2);
        }
    }
    let project = match al_core::load_project(Path::new(&path)) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let revisions = project
        .modules
        .keys()
        .map(|name| {
            (
                name.clone(),
                al_core::project_semantic_revision(&project, name)
                    .expect("loaded module has a project revision"),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"schema":1,"revisions":revisions}))
                .unwrap()
        );
    } else {
        for (name, revision) in &revisions {
            println!("{name} {revision}");
        }
    }
    ExitCode::SUCCESS
}

fn callable_signature<'a>(
    project: &'a al_core::Project,
    symbol: &str,
) -> Option<&'a al_core::Signature> {
    let (module_path, name) = symbol.rsplit_once("::")?;
    project.modules.get(module_path).and_then(|module| {
        module
            .functions
            .iter()
            .chain(&module.external)
            .find(|signature| signature.name == name)
    })
}

fn canonical_signature_types(
    snapshot: &al_core::ProjectSnapshot,
    symbol: &str,
) -> Option<Vec<String>> {
    let address = match snapshot.symbol_index.get(symbol)? {
        al_core::DeclarationAddress::Function(address)
        | al_core::DeclarationAddress::External(address) => address,
        al_core::DeclarationAddress::Type(_) => return None,
    };
    let signature = &snapshot.functions.get(address)?.signature;
    let owner = al_core::PortOwner::Function(address.clone());
    let mut types = (0..signature.arg_types.len())
        .map(|index| {
            snapshot
                .ports
                .get(&al_core::PortAddress {
                    owner: owner.clone(),
                    kind: al_core::PortKind::Parameter(index),
                })?
                .type_name
                .clone()
        })
        .collect::<Option<Vec<_>>>()?;
    types.push(
        snapshot
            .ports
            .get(&al_core::PortAddress {
                owner,
                kind: al_core::PortKind::Return,
            })?
            .type_name
            .clone()?,
    );
    Some(types)
}

fn signatures_compatible(
    project: &al_core::Project,
    snapshot: &al_core::ProjectSnapshot,
    old_symbol: &str,
    new_symbol: &str,
) -> bool {
    let (Some(old), Some(new)) = (
        callable_signature(project, old_symbol),
        callable_signature(project, new_symbol),
    ) else {
        return false;
    };
    let (Some(old_types), Some(new_types)) = (
        canonical_signature_types(snapshot, old_symbol),
        canonical_signature_types(snapshot, new_symbol),
    ) else {
        return false;
    };
    let mut old_effects = old.effects.clone();
    let mut new_effects = new.effects.clone();
    old_effects.sort();
    new_effects.sort();
    old_types == new_types
        && old.pure == new.pure
        && old_effects == new_effects
        && old.behavior == new.behavior
}

fn callable_contracts(project: &al_core::Project, symbol: &str) -> Vec<(String, String)> {
    let Some((module_path, name)) = symbol.rsplit_once("::") else {
        return Vec::new();
    };
    project
        .modules
        .get(module_path)
        .into_iter()
        .flat_map(|module| &module.contracts)
        .filter(|contract| contract.owner == name)
        .map(|contract| {
            let kind = match contract.kind {
                al_core::ContractKind::Requires => "requires",
                al_core::ContractKind::Ensures => "ensures",
            };
            (kind.to_owned(), contract.expression.clone())
        })
        .collect()
}

fn affected_domain_names(
    snapshot: &al_core::ProjectSnapshot,
    sites: &[al_core::CallSite],
) -> std::collections::BTreeSet<&'static str> {
    sites
        .iter()
        .filter_map(|site| {
            let address = al_core::RegionAddress {
                function: al_core::FunctionAddress {
                    module_path: site.module.clone(),
                    function: site.function.clone(),
                },
            };
            snapshot
                .execution
                .regions
                .get(&address)
                .map(|region| match region.domain {
                    al_core::ExecutionDomain::Compute => "compute",
                    al_core::ExecutionDomain::Relational => "relational",
                })
        })
        .collect()
}

fn affected_module_names(
    symbols: &[String],
    changed: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeSet<String> {
    symbols
        .iter()
        .filter_map(|symbol| {
            symbol
                .rsplit_once("::")
                .map(|(module, _)| module.to_owned())
        })
        .chain(changed.iter().cloned())
        .collect()
}

fn revision_map(
    project: &al_core::Project,
    modules: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeMap<String, String> {
    modules
        .iter()
        .filter(|name| project.modules.contains_key(*name))
        .map(|name| {
            (
                name.clone(),
                al_core::project_semantic_revision(project, name)
                    .expect("known module has a project revision"),
            )
        })
        .collect()
}

fn rewrite_references(
    source: &str,
    references: &[al_core::SymbolReference],
    old: &str,
    new: &str,
) -> Result<String, String> {
    let mut spans = references
        .iter()
        .filter(|reference| reference.path == old)
        .map(|reference| reference.source_span.clone())
        .collect::<Vec<_>>();
    spans.sort_by_key(|span| std::cmp::Reverse(span.byte_start));
    let mut rewritten = source.to_owned();
    for span in spans {
        if rewritten.get(span.byte_start..span.byte_end) != Some(old) {
            return Err(format!("reference span changed while staging {old}"));
        }
        rewritten.replace_range(span.byte_start..span.byte_end, new);
    }
    Ok(rewritten)
}

fn copy_staged_file(source: &Path, root: &Path, destination: &Path) -> Result<(), String> {
    let relative = source
        .strip_prefix(root)
        .map_err(|_| format!("project file {} escapes its root", source.display()))?;
    let target = destination.join(relative);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::copy(source, target).map_err(|error| error.to_string())?;
    Ok(())
}

fn copy_human_sidecar(source_module: &Path, staged_module: &Path) -> Result<(), String> {
    let sidecar = source_module.with_extension("hum");
    let metadata = match std::fs::symlink_metadata(&sidecar) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    if !metadata.file_type().is_file() {
        return Err(format!(
            "note sidecar {} is not a regular file",
            sidecar.display()
        ));
    }
    let staged_sidecar = staged_module.with_extension("hum");
    std::fs::copy(sidecar, staged_sidecar).map_err(|error| error.to_string())?;
    Ok(())
}

fn validate_project_notes(project: &al_core::Project) -> Result<Vec<String>, String> {
    let notes = al_hum::load_notes(project).map_err(|error| error.to_string())?;
    Ok(al_hum::validate_notes(project, &notes))
}

struct StagedCandidate {
    _directory: tempfile::TempDir,
    project: al_core::Project,
    changed_modules: std::collections::BTreeSet<String>,
    notes: Result<Vec<String>, String>,
}

fn stage_candidate(
    project_path: &Path,
    project: &al_core::Project,
    old: &str,
    new: &str,
) -> Result<StagedCandidate, String> {
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    if project_path.is_file()
        && project_path
            .extension()
            .is_some_and(|extension| extension == "al")
    {
        let module = project
            .modules
            .values()
            .next()
            .ok_or("project has no module")?;
        let source = std::fs::read_to_string(&module.path).map_err(|error| error.to_string())?;
        let rewritten = rewrite_references(&source, &module.references, old, new)?;
        let target = staging
            .path()
            .join(module.path.file_name().ok_or("source has no file name")?);
        std::fs::write(&target, rewritten).map_err(|error| error.to_string())?;
        copy_human_sidecar(&module.path, &target)?;
        let candidate = al_core::load_project(&target).map_err(|error| error.to_string())?;
        let note_report = validate_project_notes(&candidate);
        return Ok(StagedCandidate {
            _directory: staging,
            project: candidate,
            changed_modules: std::collections::BTreeSet::from([module.name.clone()]),
            notes: note_report,
        });
    }
    stage_manifest_project(project_path, project, old, new, staging)
}

fn stage_manifest_project(
    project_path: &Path,
    project: &al_core::Project,
    old: &str,
    new: &str,
    staging: tempfile::TempDir,
) -> Result<StagedCandidate, String> {
    let manifest_path = if project_path.is_dir() {
        project_path.join("AgentLang.toml")
    } else {
        project_path.to_path_buf()
    };
    let root = manifest_path
        .parent()
        .ok_or("manifest has no parent")?
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let manifest = std::fs::read_to_string(&manifest_path).map_err(|error| error.to_string())?;
    copy_declared_source_roots(&root, staging.path())?;
    std::fs::write(staging.path().join("AgentLang.toml"), manifest)
        .map_err(|error| error.to_string())?;
    let mut changed_modules = std::collections::BTreeSet::new();
    for module in project.modules.values() {
        let source = std::fs::read_to_string(&module.path).map_err(|error| error.to_string())?;
        let rewritten = rewrite_references(&source, &module.references, old, new)?;
        let destination = staging.path().join(
            module
                .path
                .strip_prefix(&root)
                .map_err(|error| error.to_string())?,
        );
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(&destination, rewritten).map_err(|error| error.to_string())?;
        copy_human_sidecar(&module.path, &destination)?;
        if module
            .references
            .iter()
            .any(|reference| reference.path == old)
        {
            changed_modules.insert(module.name.clone());
        }
    }
    for resource in &project.resources {
        copy_staged_file(resource, &root, staging.path())?;
    }
    let candidate = al_core::load_project(staging.path()).map_err(|error| error.to_string())?;
    let note_report = validate_project_notes(&candidate);
    Ok(StagedCandidate {
        _directory: staging,
        project: candidate,
        changed_modules,
        notes: note_report,
    })
}

fn persist_candidate_stage(
    project_path: &Path,
    project: &al_core::Project,
    candidate: &al_core::Project,
    base_revision: &str,
    candidate_revision: &str,
) -> Result<String, String> {
    let root = project_root(project_path)?;
    if !root.join("AgentLang.toml").is_file() {
        return Err("persistent staging requires an AgentLang.toml project".into());
    }
    let files = collect_staged_files(&root, project, candidate)?;
    if files.is_empty() {
        return Err("candidate contains no source changes".into());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    let stage_id = format!("patch-{:x}", now.as_nanos());
    patch_transaction::create_stage(&root, &stage_id, base_revision, candidate_revision, &files)?;
    Ok(stage_id)
}

fn project_root(path: &Path) -> Result<std::path::PathBuf, String> {
    let resolved = path.canonicalize().map_err(|error| error.to_string())?;
    if resolved.is_file() {
        resolved
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "project file has no parent".into())
    } else if resolved.is_dir() {
        Ok(resolved)
    } else {
        Err("project path is neither a file nor a directory".into())
    }
}

fn collect_staged_files(
    root: &Path,
    project: &al_core::Project,
    candidate: &al_core::Project,
) -> Result<Vec<patch_transaction::StagedFile>, String> {
    project
        .modules
        .iter()
        .map(|(name, module)| {
            let candidate_module = candidate
                .modules
                .get(name)
                .ok_or_else(|| format!("candidate dropped module {name}"))?;
            let before =
                std::fs::read_to_string(&module.path).map_err(|error| error.to_string())?;
            let after = std::fs::read_to_string(&candidate_module.path)
                .map_err(|error| error.to_string())?;
            if before == after {
                return Ok(None);
            }
            let relative = module.path.strip_prefix(root).map_err(|_| {
                format!("module {} escapes the project root", module.path.display())
            })?;
            Ok(Some(patch_transaction::StagedFile {
                path: relative.to_string_lossy().into_owned(),
                before,
                after,
            }))
        })
        .filter_map(Result::transpose)
        .collect()
}

fn validate_persisted_candidate(
    root: &Path,
    stage_id: &str,
    project: &al_core::Project,
) -> Result<(), String> {
    let (expected_revision, files) = patch_transaction::staged_candidate(root, stage_id)?;
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    copy_project_inputs(root, project, staging.path())?;
    write_candidate_overlays(staging.path(), &files)?;
    let candidate = al_core::load_project(staging.path()).map_err(|error| error.to_string())?;
    let actual_revision = al_core::project_snapshot(&candidate)
        .map_err(|error| error.to_string())?
        .revision;
    if actual_revision != expected_revision {
        return Err(format!(
            "staged revision mismatch: expected {expected_revision}, found {actual_revision}"
        ));
    }
    Ok(())
}

fn copy_project_inputs(
    root: &Path,
    project: &al_core::Project,
    destination: &Path,
) -> Result<(), String> {
    std::fs::copy(
        root.join("AgentLang.toml"),
        destination.join("AgentLang.toml"),
    )
    .map_err(|error| error.to_string())?;
    copy_declared_source_roots(root, destination)?;
    for module in project.modules.values() {
        copy_staged_file(&module.path, root, destination)?;
        let staged_module = destination.join(
            module
                .path
                .strip_prefix(root)
                .map_err(|error| error.to_string())?,
        );
        copy_human_sidecar(&module.path, &staged_module)?;
    }
    for resource in &project.resources {
        copy_staged_file(resource, root, destination)?;
    }
    Ok(())
}

fn copy_declared_source_roots(root: &Path, destination: &Path) -> Result<(), String> {
    let manifest =
        std::fs::read_to_string(root.join("AgentLang.toml")).map_err(|error| error.to_string())?;
    for source in declared_source_roots(&manifest)? {
        std::fs::create_dir_all(destination.join(source)).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn declared_source_roots(manifest: &str) -> Result<Vec<std::path::PathBuf>, String> {
    let value: toml::Value = toml::from_str(manifest).map_err(|error| error.to_string())?;
    let sources = value
        .get("project")
        .and_then(|project| project.get("sources"))
        .and_then(toml::Value::as_array)
        .ok_or_else(|| "manifest project.sources must be an array".to_string())?;
    sources.iter().map(declared_source_path).collect()
}

fn declared_source_path(value: &toml::Value) -> Result<std::path::PathBuf, String> {
    let source = value
        .as_str()
        .ok_or_else(|| "manifest source root must be a string".to_string())?;
    let path = std::path::PathBuf::from(source);
    if path.components().next().is_none()
        || path
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(format!("unsafe source root {source:?}"));
    }
    Ok(path)
}

fn write_candidate_overlays(
    root: &Path,
    files: &[patch_transaction::StagedFile],
) -> Result<(), String> {
    for file in files {
        let relative = Path::new(&file.path);
        if relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(format!("unsafe staged path {:?}", file.path));
        }
        let target = root.join(relative);
        std::fs::write(target, &file.after).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn run_publish(path: &Path, stage_id: &str, json: bool, allow_protected: bool) -> ExitCode {
    let project = match al_core::load_project(path) {
        Ok(project) => project,
        Err(error) => return print_patch_error(json, error.to_string()),
    };
    let snapshot = match al_core::project_snapshot(&project) {
        Ok(snapshot) => snapshot,
        Err(error) => return print_patch_error(json, error.to_string()),
    };
    let root = match project_root(path) {
        Ok(root) => root,
        Err(error) => return print_patch_error(json, error),
    };
    if let Err(error) = validate_persisted_candidate(&root, stage_id, &project) {
        return print_patch_error(json, format!("candidate validation failed: {error}"));
    }
    match patch_transaction::publish(&root, stage_id, &snapshot.revision, allow_protected, None) {
        Ok(()) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"schema":1,"published":true,"stage_id":stage_id})
                );
            } else {
                println!("published staged patch {stage_id}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => print_patch_error(json, error),
    }
}

fn run_recovery(path: &Path, json: bool) -> ExitCode {
    let root = match project_root(path) {
        Ok(root) => root,
        Err(error) => return print_patch_error(json, error),
    };
    match patch_transaction::recover(&root, None) {
        Ok(()) => {
            if json {
                println!("{}", serde_json::json!({"schema":1,"recovered":true}));
            } else {
                println!("recovered pending patch publication");
            }
            ExitCode::SUCCESS
        }
        Err(error) => print_patch_error(json, error),
    }
}

fn print_patch_error(json: bool, error: String) -> ExitCode {
    if json {
        println!(
            "{}",
            serde_json::json!({"schema":1,"valid":false,"error":error})
        );
    } else {
        eprintln!("{error}");
    }
    ExitCode::FAILURE
}

struct PatchRequest {
    path: String,
    old: String,
    new: String,
    base_revision: Option<String>,
    dry_run: bool,
    stage_requested: bool,
    json: bool,
}

fn run_patch(args: Vec<String>) -> ExitCode {
    let mut old = None;
    let mut new = None;
    let mut base_revision = None;
    let mut json = false;
    let mut dry_run = false;
    let mut stage_requested = false;
    let mut publish_id = None;
    let mut recover_requested = false;
    let mut allow_protected = false;
    let mut path = ".".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--stage" => stage_requested = true,
            "--recover" => recover_requested = true,
            "--allow-protected" => allow_protected = true,
            "--publish" if i + 1 < args.len() => {
                publish_id = Some(args[i + 1].clone());
                i += 1;
            }
            "--base-revision" if i + 1 < args.len() => {
                base_revision = Some(args[i + 1].clone());
                i += 1;
            }
            "--old" if i + 1 < args.len() => {
                old = Some(args[i + 1].clone());
                i += 1;
            }
            "--new" if i + 1 < args.len() => {
                new = Some(args[i + 1].clone());
                i += 1;
            }
            arg if !arg.starts_with("--") => path = arg.to_string(),
            arg => {
                eprintln!("unknown option {arg:?}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    if publish_id.is_some() && recover_requested || (dry_run && stage_requested) {
        eprintln!("patch accepts one operation at a time");
        return ExitCode::from(2);
    }
    if let Some(stage_id) = publish_id {
        return run_publish(Path::new(&path), &stage_id, json, allow_protected);
    }
    if recover_requested {
        return run_recovery(Path::new(&path), json);
    }
    if !dry_run && !stage_requested || old.is_none() || new.is_none() {
        eprintln!(
            "usage: al patch --dry-run|--stage --old OLD --new NEW [--base-revision REV] [PATH]"
        );
        return ExitCode::from(2);
    }
    run_patch_request(PatchRequest {
        path,
        old: old.unwrap(),
        new: new.unwrap(),
        base_revision,
        dry_run,
        stage_requested,
        json,
    })
}

fn run_patch_request(request: PatchRequest) -> ExitCode {
    let PatchRequest {
        path,
        old,
        new,
        base_revision,
        dry_run,
        stage_requested,
        json,
    } = request;
    let project = match al_core::load_project(Path::new(&path)) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let snapshot = match al_core::project_snapshot(&project) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            eprintln!("cannot create base snapshot: {error}");
            return ExitCode::FAILURE;
        }
    };
    let snapshot_revision = snapshot.revision.clone();
    let sites = al_core::callers(&project, &old);
    let affected = al_core::impact(&project, &old);
    let old_signature = callable_signature(&project, &old);
    let new_signature = callable_signature(&project, &new);
    let old_contracts = callable_contracts(&project, &old);
    let new_contracts = callable_contracts(&project, &new);
    let mut error = if base_revision
        .as_ref()
        .is_some_and(|requested| requested != &snapshot_revision)
    {
        Some(format!(
            "stale base snapshot: expected {}, loaded {}",
            base_revision.as_deref().unwrap(),
            snapshot_revision
        ))
    } else if old_signature.is_none() {
        Some(format!("target symbol {old} does not resolve"))
    } else if new_signature.is_none() {
        Some(format!("replacement symbol {new} does not resolve"))
    } else if !signatures_compatible(&project, &snapshot, &old, &new) {
        Some(format!(
            "replacement {new} has an incompatible callable signature"
        ))
    } else if old_contracts != new_contracts {
        Some(format!("replacement {new} has incompatible contracts"))
    } else {
        None
    };
    let mut candidate_valid = false;
    let mut candidate_snapshot_revision = None;
    let mut candidate_modules = std::collections::BTreeSet::new();
    let mut base_revisions = std::collections::BTreeMap::new();
    let mut candidate_revisions = std::collections::BTreeMap::new();
    let mut note_report = Ok(Vec::new());
    let mut stage_id = None;
    if error.is_none() {
        match stage_candidate(Path::new(&path), &project, &old, &new) {
            Ok(staged) => {
                note_report = staged.notes;
                match al_core::project_snapshot(&staged.project) {
                    Ok(candidate_snapshot) => {
                        candidate_valid = true;
                        candidate_snapshot_revision = Some(candidate_snapshot.revision.clone());
                        candidate_modules = staged.changed_modules;
                        let revision_scope = affected_module_names(&affected, &candidate_modules);
                        base_revisions = revision_map(&project, &revision_scope);
                        candidate_revisions = revision_map(&staged.project, &revision_scope);
                        if stage_requested {
                            match persist_candidate_stage(
                                Path::new(&path),
                                &project,
                                &staged.project,
                                &snapshot_revision,
                                &candidate_snapshot.revision,
                            ) {
                                Ok(identifier) => stage_id = Some(identifier),
                                Err(message) => {
                                    error = Some(format!("cannot persist stage: {message}"))
                                }
                            }
                        }
                    }
                    Err(message) => {
                        error = Some(format!("candidate snapshot failed: {message}"));
                    }
                }
            }
            Err(message) => error = Some(format!("candidate validation failed: {message}")),
        }
    }
    let affected_domains = affected_domain_names(&snapshot, &sites);
    let valid = error.is_none()
        && sites
            .iter()
            .all(|site| project.modules.contains_key(&site.module));
    let dependent_symbols = affected
        .iter()
        .filter(|symbol| symbol.as_str() != old)
        .cloned()
        .collect::<Vec<_>>();
    let site_details = sites
        .iter()
        .map(|site| {
            serde_json::json!({
                "module": site.module,
                "function": site.function,
                "node": site.node,
                "line": site.line,
                "callback": site.callback
            })
        })
        .collect::<Vec<_>>();
    let changes = serde_json::json!({
        "implementation": {"references": site_details, "modules": candidate_modules},
        "contracts": {"target": old_contracts, "replacement": new_contracts},
        "effects": {
            "target": old_signature.map(|signature| &signature.effects),
            "replacement": new_signature.map(|signature| &signature.effects)
        },
        "notes": {
            "rewritten": [],
            "warnings": note_report.as_ref().ok(),
            "error": note_report
                .as_ref()
                .err()
                .map(|message| format!("invalid note: {message}"))
        }
    });
    let response = serde_json::json!({
        "schema": 1,
        "dry_run": dry_run,
        "staged": stage_id.is_some(),
        "stage_id": stage_id.as_deref(),
        "valid": valid,
        "candidate_valid": candidate_valid,
        "error": error,
        "base_revision": snapshot_revision,
        "candidate_revision": candidate_snapshot_revision,
        "target": old,
        "replacement": new,
        "sites": site_details,
        "affected": affected,
        "dependents": dependent_symbols,
        "affected_domains": affected_domains,
        "base_revisions": base_revisions,
        "candidate_revisions": candidate_revisions,
        "changes": changes
    });
    if json {
        println!("{}", serde_json::to_string_pretty(&response).unwrap());
    } else if let Some(identifier) = &stage_id {
        println!(
            "validated and staged patch {old} -> {new} as {identifier}; source files were not changed"
        );
    } else {
        println!(
            "dry-run for {old} -> {new}: {} site(s), {} affected symbol(s); no files were changed",
            sites.len(),
            affected.len()
        );
        for site in &sites {
            println!(
                "  {}::{} @{} {}:{}",
                site.module,
                site.function,
                site.node,
                if site.callback { "callback" } else { "direct" },
                site.line
            );
        }
    }
    if valid {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
