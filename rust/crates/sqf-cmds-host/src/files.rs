//! A read-only view of the file system. Scripts can only reach files below the
//! roots and virtual mappings the host added.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use sqf_vm::args::{items, string};
use sqf_vm::{Code, Error, Frame, Registry, Result, Symbol, TypeMask, Value, Vm};

/// Largest file a script or include may read.
const MAX_FILE: u64 = 64 * 1024 * 1024;

#[derive(Default, Clone)]
pub struct Files {
    roots: Vec<PathBuf>,
    /// Virtual prefix (lower case, `/` separated, no leading slash) to directory.
    mappings: Vec<(String, PathBuf)>,
}

fn normalize(path: &str) -> String {
    path.replace('\\', "/")
}

/// Removes `.` and `..` without touching the file system.
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

pub fn display(path: &Path) -> String {
    normalize(&path.to_string_lossy())
}

impl Files {
    pub fn add_root(&mut self, directory: &Path) {
        if let Ok(absolute) = std::path::absolute(directory) {
            let absolute = clean(&absolute);
            if !self.roots.contains(&absolute) {
                self.roots.push(absolute);
            }
        }
    }

    pub fn add_mapping(&mut self, virtual_prefix: &str, directory: &Path) {
        let prefix = normalize(virtual_prefix).trim_matches('/').to_ascii_lowercase();
        if let Ok(absolute) = std::path::absolute(directory) {
            self.mappings.push((prefix, clean(&absolute)));
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.roots.first().map(PathBuf::as_path)
    }

    fn allowed(&self, path: &Path) -> bool {
        self.roots.iter().chain(self.mappings.iter().map(|m| &m.1)).any(|root| path.starts_with(root))
    }

    /// Finds an existing file. `from` is the file that refers to it.
    pub fn resolve(&self, path: &str, from: &str) -> Option<PathBuf> {
        let path = normalize(path);
        let relative = path.trim_start_matches('/');
        let lower = relative.to_ascii_lowercase();
        let mapped = self.mappings.iter().filter_map(|(prefix, directory)| {
            let rest = lower.strip_prefix(prefix.as_str())?.strip_prefix('/')?;
            Some(directory.join(&relative[relative.len() - rest.len()..]))
        });
        let beside = Path::new(from).parent().filter(|_| !from.is_empty()).map(|p| p.join(&path));
        let candidates = mapped
            .chain(Path::new(&path).is_absolute().then(|| PathBuf::from(&path)))
            .chain(beside)
            .chain(self.roots.iter().map(|root| root.join(relative)));
        candidates.map(|c| clean(&c)).find(|c| self.allowed(c) && c.is_file())
    }

    pub fn read(&self, path: &Path) -> Result<String> {
        let failed = |e: std::io::Error| Error::new(format!("cannot read {}: {e}", display(path)));
        if std::fs::metadata(path).map_err(failed)?.len() > MAX_FILE {
            return Err(Error::new(format!("{} is too large", display(path))));
        }
        Ok(String::from_utf8_lossy(&std::fs::read(path).map_err(failed)?).into_owned())
    }

    pub fn load(&self, path: &str) -> Result<(PathBuf, String)> {
        let found = self.resolve(path, "").ok_or_else(|| Error::new(format!("file not found: {path}")))?;
        let content = self.read(&found)?;
        Ok((found, content))
    }

    /// Every file below the roots with one of the extensions, sorted.
    fn all(&self, extensions: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        let mut pending: Vec<(PathBuf, u32)> = self.roots.iter().map(|r| (r.clone(), 0)).collect();
        while let Some((directory, depth)) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&directory) else { continue };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else { continue };
                let path = entry.path();
                // Symbolic links are skipped: they may leave the root.
                if kind.is_dir() && depth < 32 {
                    pending.push((path, depth + 1));
                } else if kind.is_file() {
                    let name = display(&path);
                    if extensions.iter().any(|e| name.to_ascii_lowercase().ends_with(e)) {
                        out.push(name);
                    }
                }
            }
        }
        out.sort();
        out
    }
}

/// Feeds `#include` from [`Files`].
pub struct Includes(pub Files);

impl sqf_preprocessor::Host for Includes {
    fn include(&mut self, path: &str, from: &str) -> Option<(String, String)> {
        let found = self.0.resolve(path, from)?;
        let content = self.0.read(&found).ok()?;
        Some((display(&found), content))
    }
}

fn files(vm: &mut Vm) -> Files {
    vm.state::<Files>().clone()
}

fn preprocess(vm: &mut Vm, source: &str, path: &str) -> Result<String> {
    let mut includes = Includes(files(vm));
    sqf_preprocessor::preprocess(source, path, &mut includes).map_err(|e| Error::new(format!("preprocessor: {e}")))
}

fn preprocess_file(vm: &mut Vm, path: &str) -> Result<String> {
    let (found, content) = files(vm).load(path)?;
    preprocess(vm, &content, &display(&found))
}

fn compile_file(vm: &mut Vm, path: &str, is_final: bool, prefix: &str) -> Result<Code> {
    let source = preprocess_file(vm, path)?;
    // The source starts with a `#line` directive, which needs its own line.
    let mut compiled = vm.compile(&format!("{prefix}\n{source}"))?;
    compiled.is_final = is_final;
    Ok(compiled)
}

fn exec_vm(vm: &mut Vm, args: Value, path: &Value) -> Result<Value> {
    let compiled = compile_file(vm, string(path)?, false, "")?;
    let frame = Frame::new(Rc::new(compiled)).with_local(Symbol::new("_this"), args);
    Ok(Value::object(vm.spawn(frame)))
}

pub(crate) fn register(r: &mut Registry) {
    let s = TypeMask::STRING;
    r.unary("preprocess__", s, |vm, source| Ok(preprocess(vm, string(&source)?, "")?.into()));
    r.unary("preprocessFile", s, |vm, path| Ok(preprocess_file(vm, string(&path)?)?.into()));
    r.unary("preprocessFileLineNumbers", s, |vm, path| Ok(preprocess_file(vm, string(&path)?)?.into()));
    r.unary("loadFile", s, |vm, path| Ok(files(vm).load(string(&path)?)?.1.into()));
    r.unary("fileExists", s, |vm, path| Ok(files(vm).resolve(string(&path)?, "").is_some().into()));
    r.nular("currentDirectory__", |vm| Ok(files(vm).root().map(display).unwrap_or_default().into()));
    r.unary("allFiles__", TypeMask::ARRAY, |vm, extensions| {
        let extensions =
            items(&extensions)?.iter().map(|e| string(e).map(str::to_ascii_lowercase)).collect::<Result<Vec<_>>>()?;
        Ok(Value::array(files(vm).all(&extensions).into_iter().map(Value::from).collect()))
    });
    r.unary("compileScript", TypeMask::ARRAY, |vm, spec| {
        let parts = items(&spec)?;
        let path = string(parts.first().ok_or_else(|| Error::new("compileScript: missing path"))?)?;
        let is_final = parts.get(1).and_then(Value::as_bool).unwrap_or(false);
        let prefix = parts.get(2).and_then(Value::as_str).unwrap_or_default();
        Ok(Value::Code(Rc::new(compile_file(vm, path, is_final, prefix)?)))
    });
    r.unary("execVM", s, |vm, path| exec_vm(vm, Value::Nil, &path));
    r.binary("execVM", TypeMask::ANY | TypeMask::NOTHING, s, |vm, args, path| exec_vm(vm, args, &path));
}
