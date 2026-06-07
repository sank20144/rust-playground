use regex::{Captures, Regex};
use std::{collections::BTreeMap, sync::LazyLock};

/// Rename the numbered MIR locals back to their source names so the MIR is
/// easier to read: `_0` becomes `ret`, a local with a `debug name => _N;`
/// annotation becomes `name`, and any leftover temporary becomes `tmp1`,
/// `tmp2`, ... in order. The `debug` lines are then dropped. Text outside a
/// function or constant body is left untouched.
pub fn clean_mir(mir: &str) -> String {
    let mut out = String::with_capacity(mir.len());
    let mut body = String::new();
    let mut depth = 0;

    for line in mir.split_inclusive('\n') {
        if body.is_empty() && !ITEM_START.is_match(line) {
            out.push_str(line);
            continue;
        }

        body.push_str(line);
        depth += braces(line);
        if depth <= 0 {
            out.push_str(&clean_body(&body));
            body.clear();
            depth = 0;
        }
    }

    if !body.is_empty() {
        out.push_str(&clean_body(&body));
    }

    out
}

// Using regex here instead of hooking rustc

/// The start of a function or constant item.
static ITEM_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:(?:pub\s+)?fn\s+|const\s+\S)").unwrap());

/// A numbered local, such as `_0` or `_12`.
static LOCAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b_(\d+)\b").unwrap());

/// A `debug name => _N;` annotation recording a local's source name.
static DEBUG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bdebug\s+(\w+)\s+=>\s+_(\d+)\s*;").unwrap());

/// A whole `debug ... => ...;` line, left over once the locals are renamed.
static DEBUG_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*debug\s+\w+\s+=>\s+\w+;\n").unwrap());

fn braces(line: &str) -> i32 {
    line.matches('{').count() as i32 - line.matches('}').count() as i32
}

fn clean_body(body: &str) -> String {
    let names = local_names(body);

    let renamed = LOCAL.replace_all(body, |caps: &Captures<'_>| {
        let slot: u32 = caps[1].parse().unwrap();
        match names.get(&slot) {
            Some(name) => name.clone(),
            None => caps[0].to_string(),
        }
    });

    DEBUG_LINE.replace_all(&renamed, "").into_owned()
}

fn local_names(body: &str) -> BTreeMap<u32, String> {
    let debug: BTreeMap<u32, String> = DEBUG
        .captures_iter(body)
        .map(|caps| (caps[2].parse().unwrap(), caps[1].to_string()))
        .collect();

    // ascending order keeps the temporary numbering stable
    let mut slots: Vec<u32> = LOCAL
        .captures_iter(body)
        .map(|caps| caps[1].parse().unwrap())
        .collect();
    slots.sort_unstable();
    slots.dedup();

    let mut names = BTreeMap::new();
    let mut temporaries = 0;
    for slot in slots {
        let name = if slot == 0 {
            "ret".to_string()
        } else if let Some(name) = debug.get(&slot) {
            name.clone()
        } else {
            temporaries += 1;
            format!("tmp{}", temporaries)
        };
        names.insert(slot, name);
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIR: &str = "\
// WARNING: This output format is intended for human consumers only
fn main() -> () {
    let mut _0: ();
    let _1: i32;
    let mut _2: i32;
    scope 1 {
        debug x => _1;
    }

    bb0: {
        _1 = const 5_i32;
        _2 = copy _1;
        _0 = const ();
        return;
    }
}
";

    #[test]
    fn renames_named_locals_and_drops_debug_lines() {
        let cleaned = clean_mir(MIR);

        assert!(cleaned.contains("let x: i32;"));
        assert!(cleaned.contains("x = const 5_i32;"));
        assert!(!cleaned.contains("debug x =>"));
    }

    #[test]
    fn return_place_becomes_ret() {
        let cleaned = clean_mir(MIR);

        assert!(cleaned.contains("let mut ret: ();"));
        assert!(cleaned.contains("ret = const ();"));
    }

    #[test]
    fn unnamed_temporaries_are_numbered() {
        let cleaned = clean_mir(MIR);

        // `_2` has no `debug` annotation, so it becomes the first temporary.
        assert!(cleaned.contains("let mut tmp1: i32;"));
        assert!(cleaned.contains("tmp1 = copy x;"));
    }

    #[test]
    fn content_outside_a_body_is_left_alone() {
        let cleaned = clean_mir(MIR);

        assert!(
            cleaned.contains("// WARNING: This output format is intended for human consumers only")
        );
    }
}
