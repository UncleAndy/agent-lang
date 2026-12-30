use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "AgentLang 0.1 development tool\nUsage: al <command>\nCommands:\n  modules [PATH]  List modules in an AgentLang project\n  check [PATH]    Check an AgentLang project\n  revisions [--json] [PATH]  Print project-aware semantic revisions\n  patch --dry-run --old OLD --new NEW [PATH]  Report a planned rename or reference change\n  callers [PATH] MODULE::FUNCTION  List direct call sites\n  impact [PATH] MODULE::FUNCTION   List transitive dependents\n  describe [PATH] MODULE::FUNCTION  Show a function and its nodes\n  graph [PATH] [MODULE::FUNCTION]   Show project or function graph edges\n  notes check [--strict] [PATH]   Validate human notes\n  view --export PATH OUTPUT       Export a local graph page\nOptions:\n  --json       Print JSON\n";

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

fn run_patch(args: Vec<String>) -> ExitCode {
    let mut old = None;
    let mut new = None;
    let mut json = false;
    let mut dry_run = false;
    let mut path = ".".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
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
    if !dry_run || old.is_none() || new.is_none() {
        eprintln!("usage: al patch --dry-run --old OLD --new NEW [PATH]");
        return ExitCode::from(2);
    }
    let (old, new) = (old.unwrap(), new.unwrap());
    let project = match al_core::load_project(Path::new(&path)) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let sites = al_core::callers(&project, &old);
    let affected = al_core::impact(&project, &old);
    let valid = sites
        .iter()
        .all(|site| project.modules.contains_key(&site.module));
    let response = serde_json::json!({"schema":1,"dry_run":true,"valid":valid,"target":old,"replacement":new,"sites":sites.iter().map(|s| serde_json::json!({"module":s.module,"function":s.function,"node":s.node,"line":s.line,"callback":s.callback})).collect::<Vec<_>>(),"affected":affected,"changes":{"nodes":sites.iter().map(|s| serde_json::json!({"module":s.module,"function":s.function,"node":s.node,"line":s.line,"callback":s.callback})).collect::<Vec<_>>(),"modules":sites.iter().map(|s| &s.module).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>()}});
    if json {
        println!("{}", serde_json::to_string_pretty(&response).unwrap());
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
