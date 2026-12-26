//! `sqfvm-rs`: the command line of the Rust VM. Flags follow the C++ `sqfvm`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use sqf_runtime::{Result, Runtime, Value};

const USAGE: &str = "Usage: sqfvm-rs [options] [file.sqf | file.cpp ...]
  -i, --input <file>         load a config (.cpp/.hpp) or run a script
      --input-sqf <file>     run a script
      --input-config <file>  load a config
      --sqf <code>           run code after the files
  -E, --preprocess-file <file>  print the preprocessed file
      --parse-only           check the inputs without running scripts
  -v <directory|virtual>     map a virtual path to a directory
  -m, --max-runtime <ms>     stop scripts after this time
      --no-execute-print     do not print the value of --sqf
  -a, --automated            accepted, the CLI never prompts
  -V, --verbose              accepted
      --coverage             print how many commands are implemented
  -h, --help                 show this text";

#[derive(Default)]
struct Options {
    configs: Vec<PathBuf>,
    scripts: Vec<PathBuf>,
    code: Vec<String>,
    preprocess: Vec<PathBuf>,
    mappings: Vec<(PathBuf, String)>,
    max_runtime: Option<Duration>,
    parse_only: bool,
    no_print: bool,
    coverage: bool,
}

fn parse_arguments() -> std::result::Result<Option<Options>, String> {
    let mut options = Options::default();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{argument} needs a value"));
        match argument.as_str() {
            "-h" | "--help" => return Ok(None),
            "-a" | "--automated" | "-V" | "--verbose" => {}
            "--parse-only" => options.parse_only = true,
            "--no-execute-print" => options.no_print = true,
            "--coverage" => options.coverage = true,
            "-i" | "--input" => add_input(&mut options, value()?.into()),
            "--input-sqf" => options.scripts.push(value()?.into()),
            "--input-config" => options.configs.push(value()?.into()),
            "--sqf" => options.code.push(value()?),
            "-E" | "--preprocess-file" => options.preprocess.push(value()?.into()),
            "-v" => {
                let mapping = value()?;
                let (directory, prefix) = mapping.split_once('|').ok_or("-v expects directory|virtual")?;
                options.mappings.push((directory.into(), prefix.to_string()));
            }
            "-m" | "--max-runtime" => {
                let milliseconds = value()?.parse().map_err(|_| "--max-runtime expects milliseconds")?;
                options.max_runtime = (milliseconds > 0).then(|| Duration::from_millis(milliseconds));
            }
            flag if flag.starts_with('-') && flag.len() > 1 => return Err(format!("unknown option {flag}")),
            _ => add_input(&mut options, argument.into()),
        }
    }
    Ok(Some(options))
}

fn add_input(options: &mut Options, path: PathBuf) {
    let is_config = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cpp") || e.eq_ignore_ascii_case("hpp"));
    if is_config {
        options.configs.push(path);
    } else {
        options.scripts.push(path);
    }
}

fn execute(options: &Options, runtime: &mut Runtime) -> Result<()> {
    if let Ok(directory) = std::env::current_dir() {
        // Script files are found next to the first script, then here.
        for script in &options.scripts {
            if let Some(parent) = std::path::absolute(script).ok().and_then(|p| p.parent().map(PathBuf::from)) {
                runtime.files().add_root(&parent);
            }
        }
        runtime.files().add_root(&directory);
    }
    for (directory, prefix) in &options.mappings {
        runtime.files().add_mapping(prefix, directory);
    }
    for path in &options.preprocess {
        let (name, content) = runtime.open(path)?;
        let processed = runtime.preprocess(&content, &name)?;
        println!("{processed}");
    }
    for path in &options.configs {
        let (name, content) = runtime.open(path)?;
        runtime.load_config(&content, &name)?;
    }
    for path in &options.scripts {
        let (name, content) = runtime.open(path)?;
        let code = runtime.compile(&content, &name)?;
        if !options.parse_only {
            // A script error is already reported; later inputs still run.
            let _ = runtime.vm.run(code);
        }
    }
    for source in &options.code {
        let code = runtime.compile(source, "")?;
        if options.parse_only {
            continue;
        }
        if let Ok(value) = runtime.vm.run(code) {
            if !options.no_print && !matches!(value, Value::Nil) {
                println!("{value}");
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let options = match parse_arguments() {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut runtime = Runtime::default();
    runtime.vm.options.max_runtime = options.max_runtime;
    if options.coverage {
        let (done, all) = runtime.vm.registry.coverage();
        println!("{done} of {all} command names have at least one implementation");
    }
    let result = execute(&options, &mut runtime);
    if let Err(error) = result {
        eprintln!("[ERR] {error}");
        return ExitCode::from(1);
    }
    let code = runtime.vm.exit_code.unwrap_or(0);
    let _ = std::io::Write::flush(&mut std::io::stdout());
    std::process::exit(code)
}
