use crate::*;

fn vm() -> Vm {
    let mut registry = Registry::default();
    registry.binary("+", TypeMask::NUMBER, TypeMask::NUMBER, |_, a, b| {
        Ok(Value::Number(a.as_number().unwrap_or(0.0) + b.as_number().unwrap_or(0.0)))
    });
    registry
        .unary_flow("call", TypeMask::CODE, |_, v| Ok(Flow::call(Frame::new(v.as_code().expect("masked").clone()))));
    let mut vm = Vm::new(registry);
    vm.err = Box::new(std::io::sink());
    vm
}

fn run(source: &str) -> Result<Value> {
    let mut vm = vm();
    let code = vm.compile(source)?;
    vm.run(code)
}

#[test]
fn runs_statements_and_scopes() {
    let value = run("private _a = 1; call { _a = _a + 2 }; _a + 39").unwrap();
    assert_eq!(value.as_number(), Some(42.0));
}

#[test]
fn nil_arguments_give_nil() {
    assert!(run("_missing + 1").unwrap().is_nil());
}

#[test]
fn unimplemented_commands_are_errors() {
    assert!(run("diag_log 1").unwrap_err().to_string().contains("not implemented"));
}
