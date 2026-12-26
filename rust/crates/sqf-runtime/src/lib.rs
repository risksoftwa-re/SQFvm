//! The assembled interpreter: a VM with every command library registered, and
//! helpers to load files. Embedders and the CLI use this crate.

use std::path::Path;

pub use sqf_cmds_host::Files;
pub use sqf_vm::{Error, Registry, Result, Value, Vm, VmOptions};

use sqf_cmds_config::ConfigState;
use sqf_cmds_host::Includes;

/// All command libraries of the project.
pub fn registry() -> Registry {
    let mut registry = Registry::default();
    sqf_cmds_base::register(&mut registry);
    sqf_cmds_collections::register(&mut registry);
    sqf_cmds_string::register(&mut registry);
    sqf_cmds_flow::register(&mut registry);
    sqf_cmds_config::register(&mut registry);
    sqf_cmds_host::register(&mut registry);
    registry
}

pub struct Runtime {
    pub vm: Vm,
}

impl Default for Runtime {
    fn default() -> Self {
        Runtime { vm: Vm::new(registry()) }
    }
}

/// `__EVAL` and `__EXEC`, run in the parsing namespace.
struct Evaluating<'a> {
    vm: &'a mut Vm,
    includes: Includes,
}

impl sqf_preprocessor::Host for Evaluating<'_> {
    fn include(&mut self, path: &str, from: &str) -> Option<(String, String)> {
        self.includes.include(path, from)
    }

    fn evaluate(&mut self, source: &str, exec_only: bool) -> Option<String> {
        let code = self.vm.compile(source).ok()?;
        let value = self.vm.run_in(code, sqf_vm::Namespace::Parsing).ok()?;
        Some(match value {
            _ if exec_only => String::new(),
            Value::String(s) => s.to_string(),
            other => other.to_string(),
        })
    }
}

impl Runtime {
    pub fn files(&mut self) -> &mut Files {
        self.vm.state::<Files>()
    }

    /// Makes the file's directory readable to scripts and returns its content.
    pub fn open(&mut self, path: &Path) -> Result<(String, String)> {
        let absolute = std::path::absolute(path).map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
        if let Some(parent) = absolute.parent() {
            self.files().add_root(parent);
        }
        let content = self.files().read(&absolute)?;
        Ok((absolute.to_string_lossy().replace('\\', "/"), content))
    }

    pub fn preprocess(&mut self, source: &str, path: &str) -> Result<String> {
        let includes = Includes(self.files().clone());
        let mut host = Evaluating { vm: &mut self.vm, includes };
        sqf_preprocessor::preprocess(source, path, &mut host).map_err(|e| Error::new(format!("preprocessor: {e}")))
    }

    /// Preprocesses and merges a config file into the config tree.
    pub fn load_config(&mut self, source: &str, path: &str) -> Result<()> {
        let processed = self.preprocess(source, path)?;
        let config = self.vm.state::<ConfigState>().0.clone();
        let parsed = sqf_config::parse_into(&mut config.borrow_mut(), &processed);
        parsed.map_err(|e| Error::new(format!("{path}: {e}")))
    }

    /// Preprocesses and compiles without running.
    pub fn compile(&mut self, source: &str, path: &str) -> Result<sqf_core::Code> {
        let processed = self.preprocess(source, path)?;
        self.vm.compile(&processed)
    }

    pub fn run(&mut self, source: &str, path: &str) -> Result<Value> {
        let code = self.compile(source, path)?;
        self.vm.run(code)
    }
}
