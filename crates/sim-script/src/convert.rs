//! Conversions between Rhai values and sim-core values, and argument readers used by the natives.

use std::collections::BTreeMap;

use rhai::{Array, Dynamic, FnPtr, ImmutableString, Map, FLOAT, INT};
use xivsim_sim_core::{Slot, Text, TextArg, Value, Vec2};

/// Error of a native: a message, the position is filled by Rhai at the call site.
pub type NativeResult<T> = Result<T, Box<rhai::EvalAltResult>>;

pub fn err<T>(msg: impl Into<String>) -> NativeResult<T> {
    Err(msg.into().into())
}

/// A sim value as a Rhai value.
pub fn to_dyn(v: &Value) -> Dynamic {
    match v {
        Value::Unit => Dynamic::UNIT,
        Value::Bool(b) => Dynamic::from_bool(*b),
        Value::Int(i) => Dynamic::from_int(*i),
        Value::Float(f) => Dynamic::from_float(*f),
        Value::Str(s) => Dynamic::from(s.clone()),
        Value::Vec2(p) => Dynamic::from(*p),
        Value::Array(a) => Dynamic::from_array(a.iter().map(to_dyn).collect()),
        Value::Map(m) => {
            let mut out = Map::new();
            for (k, v) in m {
                out.insert(k.as_str().into(), to_dyn(v));
            }
            Dynamic::from_map(out)
        }
    }
}

/// A Rhai value as a state value (02 §3.4): `()`, bool, INT, FLOAT, string, Vec2, array, map. Anything else (Text,
/// function pointer, ...) is refused so the state stays serializable.
pub fn from_dyn(d: &Dynamic) -> Result<Value, String> {
    let d = d.flatten_clone();
    if d.is_unit() {
        return Ok(Value::Unit);
    }
    if let Ok(b) = d.as_bool() {
        return Ok(Value::Bool(b));
    }
    if let Ok(i) = d.as_int() {
        return Ok(Value::Int(i));
    }
    if let Ok(f) = d.as_float() {
        return Ok(Value::Float(f));
    }
    if d.is_string() {
        return Ok(Value::Str(d.into_string().unwrap_or_default()));
    }
    if let Some(v) = d.clone().try_cast::<Vec2>() {
        return Ok(Value::Vec2(v));
    }
    if d.is_array() {
        let a = d.cast::<Array>();
        return Ok(Value::Array(a.iter().map(from_dyn).collect::<Result<_, _>>()?));
    }
    if d.is_map() {
        let m = d.cast::<Map>();
        let mut out = BTreeMap::new();
        for (k, v) in m.iter() {
            out.insert(k.to_string(), from_dyn(v)?);
        }
        return Ok(Value::Map(out));
    }
    Err(format!("a value of type {} cannot be kept in the script state", d.type_name()))
}

// ---------------------------------------------------------------------------------------------------------------------
// Argument readers (numbers accept INT and FLOAT: a literal `3` is an INT in Rhai)
// ---------------------------------------------------------------------------------------------------------------------

pub fn num(d: &Dynamic, what: &str) -> NativeResult<f64> {
    if let Ok(f) = d.as_float() {
        return Ok(f);
    }
    if let Ok(i) = d.as_int() {
        return Ok(i as f64);
    }
    err(format!("{what}: number expected, got {}", d.type_name()))
}

pub fn int(d: &Dynamic, what: &str) -> NativeResult<INT> {
    d.as_int().or_else(|_| err(format!("{what}: integer expected, got {}", d.type_name())))
}

pub fn uint(d: &Dynamic, what: &str) -> NativeResult<u32> {
    let i = int(d, what)?;
    u32::try_from(i).or_else(|_| err(format!("{what}: {i} out of range")))
}

pub fn boolean(d: &Dynamic, what: &str) -> NativeResult<bool> {
    d.as_bool().or_else(|_| err(format!("{what}: bool expected, got {}", d.type_name())))
}

pub fn string(d: &Dynamic, what: &str) -> NativeResult<String> {
    if d.is_string() {
        return Ok(d.clone().into_string().unwrap_or_default());
    }
    err(format!("{what}: string expected, got {}", d.type_name()))
}

pub fn vec2(d: &Dynamic, what: &str) -> NativeResult<Vec2> {
    d.clone().try_cast::<Vec2>().map(Ok).unwrap_or_else(|| err(format!("{what}: Vec2 expected, got {}", d.type_name())))
}

pub fn array(d: &Dynamic, what: &str) -> NativeResult<Array> {
    if d.is_array() {
        return Ok(d.clone().cast::<Array>());
    }
    err(format!("{what}: array expected, got {}", d.type_name()))
}

pub fn map(d: &Dynamic, what: &str) -> NativeResult<Map> {
    if d.is_map() {
        return Ok(d.clone().cast::<Map>());
    }
    err(format!("{what}: map expected, got {}", d.type_name()))
}

pub fn slot(d: &Dynamic, what: &str) -> NativeResult<Slot> {
    let s = string(d, what)?;
    Slot::from_key(&s).map(Ok).unwrap_or_else(|| err(format!("{what}: {s:?} is not a role key (t1..r2)")))
}

pub fn slots(d: &Dynamic, what: &str) -> NativeResult<Vec<Slot>> {
    array(d, what)?.iter().map(|e| slot(e, what)).collect()
}

/// A `Text` parameter refuses strings (06 §5.1: runtime guarantee against hard-coded text).
pub fn text(d: &Dynamic, what: &str) -> NativeResult<Text> {
    if let Some(t) = d.clone().try_cast::<Text>() {
        return Ok(t);
    }
    if d.is_string() {
        return err(format!("{what}: text parameter needs t(\"key\")"));
    }
    err(format!("{what}: Text expected (built with t()), got {}", d.type_name()))
}

/// Options map field, if present.
pub fn opt<'a>(m: &'a Map, key: &str) -> Option<&'a Dynamic> {
    m.get(key).filter(|v| !v.is_unit())
}

/// Refuses unknown option names (catches typos).
pub fn check_opts(m: &Map, allowed: &[&str], what: &str) -> NativeResult<()> {
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return err(format!("{what}: unknown option {k:?} (allowed: {allowed:?})"));
        }
    }
    Ok(())
}

pub fn is_fn_ptr(d: &Dynamic) -> bool {
    d.is::<FnPtr>()
}

/// Argument of `t()` (06 §2, 02 §5.9): INT -> Int, string -> Raw, Text -> nested, TextArg as is; a bare FLOAT is
/// refused (use num()).
pub fn text_arg(d: &Dynamic, name: &str) -> NativeResult<TextArg> {
    if let Ok(i) = d.as_int() {
        return Ok(TextArg::Int(i));
    }
    if d.is_string() {
        return Ok(TextArg::Raw(d.clone().into_string().unwrap_or_default()));
    }
    if let Some(t) = d.clone().try_cast::<Text>() {
        return Ok(TextArg::Text(Box::new(t)));
    }
    if let Some(a) = d.clone().try_cast::<TextArg>() {
        return Ok(a);
    }
    if d.as_float().is_ok() {
        return err(format!("t(): argument {name} is a FLOAT: format it with num(value, decimals)"));
    }
    err(format!("t(): argument {name} has type {}, expected INT, string, Text or a ref", d.type_name()))
}

pub fn istr(s: &str) -> ImmutableString {
    s.into()
}

pub fn float(f: f64) -> Dynamic {
    Dynamic::from_float(f as FLOAT)
}
