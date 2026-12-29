use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "AgentLang 0.1 development tool\nUsage: al <command>\nCommands:\n  modules [PATH]  List modules in an AgentLang project\n  check [PATH]    Check an AgentLang project\nOptions:\n  --json       Print JSON\n";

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
    match al_core::load_project(Path::new(&path)) {
        Ok(project) => {
            if command == "check" {
                // The structural loader checks manifests, module identity and the 0.1 shape. It does not yet prove semantics.
                if json {
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema":1,"level":"structural","language":project.language,"modules":project.modules.len(),"entry":project.entry})).unwrap());
                } else {
                    println!(
                        "ok: structural load only; semantic checks are not implemented ({} module(s))",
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
            ExitCode::FAILURE
        }
    }
}
