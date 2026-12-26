//! Vectors, distances, matrices and Bezier curves over number arrays.

use sqf_vm::args::{items, number};
use sqf_vm::{Error, Registry, Result, TypeMask, Value};

const A: TypeMask = TypeMask::ARRAY;
const N: TypeMask = TypeMask::NUMBER;

fn vector(v: &Value) -> Result<Vec<f32>> {
    items(v)?.iter().map(number).collect()
}

/// A position or direction: 2D is extended with a zero height.
fn vector3(v: &Value) -> Result<[f32; 3]> {
    match *vector(v)?.as_slice() {
        [x, y] => Ok([x, y, 0.0]),
        [x, y, z] => Ok([x, y, z]),
        _ => Err(Error::new("expected a 2D or 3D vector")),
    }
}

fn out(v: impl IntoIterator<Item = f32>) -> Value {
    Value::array(v.into_iter().map(Value::Number).collect())
}

/// Element by element; a shorter vector counts as zeros.
fn zip(a: &Value, b: &Value, f: fn(f32, f32) -> f32) -> Result<Value> {
    let (a, b) = (vector(a)?, vector(b)?);
    let at = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(0.0);
    Ok(out((0..a.len().max(b.len())).map(|i| f(at(&a, i), at(&b, i)))))
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn magnitude(a: &[f32]) -> f32 {
    dot(a, a).sqrt()
}

fn normalized(a: &[f32]) -> Vec<f32> {
    let length = magnitude(a);
    a.iter().map(|x| if length == 0.0 { 0.0 } else { x / length }).collect()
}

fn distance_squared(a: &Value, b: &Value, dimensions: usize) -> Result<f32> {
    let (a, b) = (vector3(a)?, vector3(b)?);
    Ok((0..dimensions).map(|i| (a[i] - b[i]).powi(2)).sum())
}

fn matrix(v: &Value) -> Result<Vec<Vec<f32>>> {
    let rows = items(v)?.iter().map(vector).collect::<Result<Vec<_>>>()?;
    if rows.iter().any(|r| r.len() != rows[0].len()) {
        return Err(Error::new("matrix rows differ in length"));
    }
    Ok(rows)
}

fn matrix_out(rows: Vec<Vec<f32>>) -> Value {
    Value::array(rows.into_iter().map(out).collect())
}

fn transpose(m: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let width = m.first().map_or(0, Vec::len);
    (0..width).map(|c| m.iter().map(|row| row[c]).collect()).collect()
}

/// Largest matrix product computed, so a script cannot exhaust memory.
const MAX_CELLS: usize = 1_000_000;

fn multiply(a: &Value, b: &Value) -> Result<Value> {
    let (Ok(a), Ok(b)) = (matrix(a), matrix(b)) else { return Ok(Value::array(Vec::new())) };
    let columns = transpose(&b);
    if a.first().map_or(0, Vec::len) != b.len() || a.len().saturating_mul(columns.len()) > MAX_CELLS {
        return Ok(Value::array(Vec::new()));
    }
    Ok(matrix_out(a.iter().map(|row| columns.iter().map(|col| dot(row, col)).collect()).collect()))
}

/// A Bezier curve through numbers or positions.
fn bezier(t: &Value, points: &Value) -> Result<Value> {
    let t = number(t)?;
    let list = items(points)?;
    if list.len() > 64 {
        return Err(Error::new("bezierInterpolation: too many control points"));
    }
    let scalar = list.first().is_some_and(|p| p.as_number().is_some());
    let mut points: Vec<Vec<f32>> = if scalar {
        list.iter().map(|p| number(p).map(|n| vec![n])).collect::<Result<_>>()?
    } else {
        list.iter().map(|p| vector3(p).map(Vec::from)).collect::<Result<_>>()?
    };
    while points.len() > 1 {
        points = points.windows(2).map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| a + (b - a) * t).collect()).collect();
    }
    let result = points.pop().ok_or_else(|| Error::new("bezierInterpolation needs points"))?;
    Ok(if scalar { Value::Number(result[0]) } else { out(result) })
}

pub(crate) fn register(r: &mut Registry) {
    r.binary("vectorAdd", A, A, |_, a, b| zip(&a, &b, |x, y| x + y));
    r.binary("vectorDiff", A, A, |_, a, b| zip(&a, &b, |x, y| x - y));
    r.binary("vectorMultiply", A, A, |_, a, b| zip(&a, &b, |x, y| x * y));
    r.binary("vectorMultiply", A, N, |_, a, n| {
        let n = number(&n)?;
        Ok(out(vector(&a)?.into_iter().map(|x| x * n)))
    });
    r.binary("vectorDotProduct", A, A, |_, a, b| Ok(dot(&vector(&a)?, &vector(&b)?).into()));
    r.binary("vectorCrossProduct", A, A, |_, a, b| {
        let ([ax, ay, az], [bx, by, bz]) = (vector3(&a)?, vector3(&b)?);
        Ok(out([ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]))
    });
    r.unary("vectorMagnitude", A, |_, a| Ok(magnitude(&vector(&a)?).into()));
    r.unary("vectorMagnitudeSqr", A, |_, a| {
        let a = vector(&a)?;
        Ok(dot(&a, &a).into())
    });
    r.unary("vectorNormalized", A, |_, a| Ok(out(normalized(&vector(&a)?))));
    r.binary("vectorFromTo", A, A, |_, a, b| {
        let (a, b) = (vector3(&a)?, vector3(&b)?);
        Ok(out(normalized(&[b[0] - a[0], b[1] - a[1], b[2] - a[2]])))
    });
    r.binary("vectorCos", A, A, |_, a, b| {
        let (a, b) = (vector(&a)?, vector(&b)?);
        Ok(dot(&normalized(&a), &normalized(&b)).into())
    });
    r.binary("vectorDistance", A, A, |_, a, b| Ok(distance_squared(&a, &b, 3)?.sqrt().into()));
    r.binary("vectorDistanceSqr", A, A, |_, a, b| Ok(distance_squared(&a, &b, 3)?.into()));
    r.binary("distance", A, A, |_, a, b| Ok(distance_squared(&a, &b, 3)?.sqrt().into()));
    r.binary("distance", N, N, |_, a, b| Ok(number(&a)?.hypot(number(&b)?).into()));
    r.binary("distanceSqr", A, A, |_, a, b| Ok(distance_squared(&a, &b, 3)?.into()));
    r.binary("distanceSqr", N, N, |_, a, b| Ok((number(&a)?.powi(2) + number(&b)?.powi(2)).into()));
    r.binary("distance2D", A, A, |_, a, b| Ok(distance_squared(&a, &b, 2)?.sqrt().into()));
    r.unary("vectorLinearConversion", A, |_, spec| {
        let parts = items(&spec)?;
        if !(5..=6).contains(&parts.len()) {
            return Err(Error::new("vectorLinearConversion expects 5 or 6 elements"));
        }
        let (from, to, mut x) = (number(&parts[0])?, number(&parts[1])?, number(&parts[2])?);
        if parts.get(5).and_then(Value::as_bool) == Some(true) {
            x = x.clamp(from.min(to), from.max(to));
        }
        let at = if from == to { 0.0 } else { (x - from) / (to - from) };
        let (a, b) = (vector3(&parts[3])?, vector3(&parts[4])?);
        Ok(out((0..3).map(|i| a[i] + (b[i] - a[i]) * at)))
    });
    r.unary("matrixTranspose", A, |_, m| Ok(matrix_out(transpose(&matrix(&m)?))));
    r.binary("matrixMultiply", A, A, |_, a, b| multiply(&a, &b));
    r.binary("bezierInterpolation", N, A, |_, t, points| bezier(&t, &points));
}
