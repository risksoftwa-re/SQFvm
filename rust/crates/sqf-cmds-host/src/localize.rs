//! `localize` over `stringtable.xml`, and the wall clock.

use std::collections::HashMap;
use std::rc::Rc;

use sqf_vm::args::string;
use sqf_vm::{Registry, Result, TypeMask, Value, Vm};

use crate::Files;

#[derive(Default)]
struct Strings(Option<Rc<HashMap<String, String>>>);

fn decode(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Keys and their English (else original) text.
fn parse(xml: &str) -> HashMap<String, String> {
    let element = |body: &str, name: &str| {
        let after = body.split_once(&format!("<{name}>"))?.1;
        Some(decode(after.split_once(&format!("</{name}>"))?.0))
    };
    xml.split("<Key ")
        .skip(1)
        .filter_map(|key| {
            let id = key.split_once("ID=\"")?.1.split_once('"')?.0;
            let body = key.split_once("</Key>")?.0;
            let text = element(body, "English").or_else(|| element(body, "Original"))?;
            Some((id.to_ascii_lowercase(), text))
        })
        .collect()
}

fn table(vm: &mut Vm) -> Rc<HashMap<String, String>> {
    if let Some(table) = &vm.state::<Strings>().0 {
        return table.clone();
    }
    let content = vm.state::<Files>().load("stringtable.xml").map(|f| f.1).unwrap_or_default();
    let table = Rc::new(parse(&content));
    vm.state::<Strings>().0 = Some(table.clone());
    table
}

fn lookup(vm: &mut Vm, key: &Value) -> Result<Option<String>> {
    let key = string(key)?.trim_start_matches('$').to_ascii_lowercase();
    Ok(table(vm).get(&key).cloned())
}

/// `[year, month, day, hour, minute, second, millisecond]` in UTC.
fn now() -> Value {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs();
    // Howard Hinnant's days-to-civil algorithm.
    let z = (seconds / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let parts = [
        year,
        month,
        day,
        (seconds / 3600 % 24) as i64,
        (seconds / 60 % 60) as i64,
        (seconds % 60) as i64,
        i64::from(since.subsec_millis()),
    ];
    Value::array(parts.into_iter().map(|p| Value::Number(p as f32)).collect())
}

pub(crate) fn register(r: &mut Registry) {
    r.unary("localize", TypeMask::STRING, |vm, k| Ok(lookup(vm, &k)?.unwrap_or_default().into()));
    r.unary("isLocalized", TypeMask::STRING, |vm, k| Ok(lookup(vm, &k)?.is_some().into()));
    r.nular("systemTime", |_| Ok(now()));
    r.nular("systemTimeUTC", |_| Ok(now()));
}
