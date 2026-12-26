use sqf_vm::args::{boolean, items, number};
use sqf_vm::{Error, Registry, Result, TypeMask, Value, Vm};

const N: TypeMask = TypeMask::NUMBER;

/// Registers a function of one number.
macro_rules! unary {
    ($r:ident, $($name:literal => $f:expr),* $(,)?) => {
        $($r.unary($name, N, |_, v| {
            let f: fn(f32) -> f32 = $f;
            Ok(Value::Number(f(number(&v)?)))
        });)*
    };
}

macro_rules! binary {
    ($r:ident, $($name:literal => $f:expr),* $(,)?) => {
        $($r.binary($name, N, N, |_, a, b| {
            let f: fn(f32, f32) -> Result<f32> = $f;
            Ok(Value::Number(f(number(&a)?, number(&b)?)?))
        });)*
    };
}

macro_rules! compare {
    ($r:ident, $($name:literal => $f:expr),* $(,)?) => {
        $($r.binary($name, N, N, |_, a, b| {
            let f: fn(f32, f32) -> bool = $f;
            Ok(Value::Bool(f(number(&a)?, number(&b)?)))
        });)*
    };
}

/// Division by zero gives 0, as in the C++ VM.
fn divide(a: f32, b: f32, f: fn(f32, f32) -> f32) -> Result<f32> {
    Ok(if b == 0.0 { 0.0 } else { f(a, b) })
}

/// `==` compares numbers, text ignoring case, and references.
fn loose_equals(a: &Value, b: &Value) -> Result<bool> {
    match (a, b) {
        (Value::String(a), Value::String(b)) => Ok(a.eq_ignore_ascii_case(b)),
        (Value::Number(_), Value::Number(_))
        | (Value::Bool(_), Value::Bool(_))
        | (Value::Object(_), Value::Object(_)) => Ok(a.equals(b)),
        _ => Err(Error::new(format!("== cannot compare {} and {}", a.value_type().name(), b.value_type().name()))),
    }
}

/// A small xorshift generator; the game's sequences are not documented.
struct Random(u64);

impl Default for Random {
    fn default() -> Self {
        let seed =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Random(seed | 1)
    }
}

/// Uniform in `0..1`.
fn unit(vm: &mut Vm) -> f32 {
    let state = &mut vm.state::<Random>().0;
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 40) as f32 / (1u64 << 24) as f32
}

/// Picks a value with a chance proportional to its weight. `at` is in `0..1`.
fn weighted(values: &[Value], weights: &[f32], at: f32) -> Value {
    let total: f32 = weights.iter().take(values.len()).map(|w| w.max(0.0)).sum();
    let mut left = at * total;
    for (value, weight) in values.iter().zip(weights) {
        if *weight > 0.0 {
            left -= weight;
            if left <= 0.0 {
                return value.clone();
            }
        }
    }
    Value::Nil
}

/// Deterministic value in `0..1` for a seed.
fn seeded(seed: f32, x: f32, y: f32) -> f32 {
    let mut h =
        u64::from(seed.to_bits()) ^ u64::from(x.to_bits()).rotate_left(21) ^ u64::from(y.to_bits()).rotate_left(42);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((h ^ (h >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

/// `random [min, mid, max]`: a triangular-ish spread around `mid`.
fn spread(range: &Value, at: f32) -> Result<f32> {
    let parts = items(range)?;
    let [min, mid, max] = parts.as_slice() else { return Err(Error::new("random expects [min, mid, max]")) };
    let (min, mid, max) = (number(min)?, number(mid)?, number(max)?);
    Ok(if at < 0.5 { min + (mid - min) * at * 2.0 } else { mid + (max - mid) * (at - 0.5) * 2.0 })
}

fn linear_conversion(spec: &Value) -> Result<Value> {
    let parts = items(spec)?;
    if !(5..=6).contains(&parts.len()) {
        return Err(Error::new("linearConversion expects 5 or 6 elements"));
    }
    let n = |i: usize| number(&parts[i]);
    let (from, to, mut x, a, b) = (n(0)?, n(1)?, n(2)?, n(3)?, n(4)?);
    if parts.len() == 6 && boolean(&parts[5])? {
        x = x.clamp(from.min(to), from.max(to));
    }
    Ok(Value::Number(if from == to { a } else { a + (x - from) / (to - from) * (b - a) }))
}

pub(crate) fn register(r: &mut Registry) {
    r.nular("true", |_| Ok(true.into()));
    r.nular("false", |_| Ok(false.into()));
    r.nular("nil", |_| Ok(Value::Nil));
    r.nular("pi", |_| Ok(std::f32::consts::PI.into()));

    r.binary("+", N, N, |_, a, b| Ok((number(&a)? + number(&b)?).into()));
    r.binary("-", N, N, |_, a, b| Ok((number(&a)? - number(&b)?).into()));
    r.binary("*", N, N, |_, a, b| Ok((number(&a)? * number(&b)?).into()));
    r.unary("-", N, |_, v| Ok((-number(&v)?).into()));
    r.unary("+", N, |_, v| Ok(v));
    binary!(r,
        "/" => |a, b| divide(a, b, |a, b| a / b),
        "%" => |a, b| divide(a, b, |a, b| a % b),
        "mod" => |a, b| divide(a, b, |a, b| a % b),
        "^" => |a, b| Ok(a.powf(b)),
        "max" => |a, b| Ok(a.max(b)),
        "min" => |a, b| Ok(a.min(b)),
        "atan2" => |a, b| Ok(f64::from(a).atan2(f64::from(b)).to_degrees() as f32),
    );
    unary!(r,
        "abs" => f32::abs,
        "ceil" => f32::ceil,
        "floor" => f32::floor,
        "round" => |x| (x + 0.5).floor(),
        "sqrt" => f32::sqrt,
        "exp" => f32::exp,
        "ln" => f32::ln,
        "log" => f32::log10,
        "sin" => |x| x.to_radians().sin(),
        "cos" => |x| x.to_radians().cos(),
        "tan" => |x| x.to_radians().tan(),
        "tg" => |x| x.to_radians().tan(),
        "asin" => |x| f64::from(x).asin().to_degrees() as f32,
        "acos" => |x| f64::from(x).acos().to_degrees() as f32,
        "atan" => |x| f64::from(x).atan().to_degrees() as f32,
        "deg" => f32::to_degrees,
        "rad" => f32::to_radians,
    );
    r.unary("finite", N, |_, v| Ok(number(&v)?.is_finite().into()));

    compare!(r,
        "<" => |a, b| a < b,
        ">" => |a, b| a > b,
        "<=" => |a, b| a <= b,
        ">=" => |a, b| a >= b,
    );
    r.binary("==", TypeMask::ANY, TypeMask::ANY, |_, a, b| Ok(loose_equals(&a, &b)?.into()));
    r.binary("!=", TypeMask::ANY, TypeMask::ANY, |_, a, b| Ok((!loose_equals(&a, &b)?).into()));

    r.unary("random", N, |vm, v| Ok((unit(vm) * number(&v)?).into()));
    r.unary("random", TypeMask::ARRAY, |vm, v| {
        let at = unit(vm);
        Ok(spread(&v, at)?.into())
    });
    r.binary("random", N, N, |_, seed, max| Ok((seeded(number(&seed)?, 0.0, 0.0) * number(&max)?).into()));
    r.binary("random", N, TypeMask::ARRAY, |_, seed, range| {
        let parts = items(&range)?;
        let seed = number(&seed)?;
        if parts.len() == 3 {
            return Ok(spread(&range, seeded(seed, 0.0, 0.0))?.into());
        }
        let coordinate = |i: usize| parts.get(i).map_or(Ok(0.0), number);
        Ok(seeded(seed, coordinate(0)?, coordinate(1)?).into())
    });
    r.unary("selectRandom", TypeMask::ARRAY, |vm, v| {
        let at = unit(vm);
        let list = items(&v)?;
        let index = ((at * list.len() as f32) as usize).min(list.len().saturating_sub(1));
        Ok(list.get(index).cloned().unwrap_or_default())
    });
    r.unary("selectRandomWeighted", TypeMask::ARRAY, |vm, v| {
        // `[value, weight, value, weight, ...]`.
        let list = items(&v)?;
        let values: Vec<Value> = list.iter().step_by(2).cloned().collect();
        let weights = list.iter().skip(1).step_by(2).map(number).collect::<Result<Vec<_>>>()?;
        let at = unit(vm);
        Ok(weighted(&values, &weights, at))
    });
    r.binary("selectRandomWeighted", TypeMask::ARRAY, TypeMask::ARRAY, |vm, values, weights| {
        let weights = items(&weights)?.iter().map(number).collect::<Result<Vec<_>>>()?;
        let values = items(&values)?;
        let at = unit(vm);
        Ok(weighted(&values, &weights, at))
    });
    r.unary("linearConversion", TypeMask::ARRAY, |_, v| linear_conversion(&v));
}
