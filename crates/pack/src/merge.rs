//! Key-wise merge of TOML tables between layers (03 §2.2).

use toml::{Table, Value};

/// Files merged key by key between `common` and the fight layer (03 §2.2). The `.ftl` files are merged by Fluent
/// message id in [`crate::i18n`].
pub fn is_merged_toml(path: &str) -> bool {
    matches!(path, "ids.toml" | "party.toml" | "theme.toml" | "game/index.toml")
        || (path.starts_with("locales/game.") && path.ends_with(".toml") && !path[8..].contains('/'))
}

/// Recursive merge: at equal key the fight value replaces the base one; tables merge recursively; arrays and scalars
/// are replaced whole, except arrays of tables whose every element has an `id` (or every element a `key`): those are
/// merged element by element on that field, fight elements replacing base ones in place, new ones appended.
pub fn merge_tables(base: &Table, over: &Table) -> Table {
    let mut out = base.clone();
    for (k, v) in over {
        let merged = match (out.get(k), v) {
            (Some(Value::Table(a)), Value::Table(b)) => Value::Table(merge_tables(a, b)),
            (Some(Value::Array(a)), Value::Array(b)) => match merge_arrays_of_tables(a, b) {
                Some(m) => Value::Array(m),
                None => v.clone(),
            },
            _ => v.clone(),
        };
        out.insert(k.clone(), merged);
    }
    out
}

fn ident_field(items: &[Value]) -> Option<&'static str> {
    ["id", "key"]
        .into_iter()
        .find(|f| !items.is_empty() && items.iter().all(|e| e.as_table().is_some_and(|t| t.contains_key(*f))))
}

fn merge_arrays_of_tables(base: &[Value], over: &[Value]) -> Option<Vec<Value>> {
    let f = ident_field(base)?;
    if ident_field(over) != Some(f) && !over.is_empty() {
        return None;
    }
    let mut out: Vec<Value> = base.to_vec();
    for o in over {
        let id = o.as_table()?.get(f)?;
        match out.iter_mut().find(|e| e.as_table().and_then(|t| t.get(f)) == Some(id)) {
            Some(slot) => *slot = o.clone(),
            None => out.push(o.clone()),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Table {
        s.parse::<Table>().unwrap()
    }

    #[test]
    fn tables_merge_and_scalars_replace() {
        let m = merge_tables(&t("[a]\nx = 1\ny = [1, 2]\n[b]\nz = 3"), &t("[a]\ny = [9]\nw = 4"));
        assert_eq!(m["a"]["x"].as_integer(), Some(1));
        assert_eq!(m["a"]["y"].as_array().unwrap().len(), 1);
        assert_eq!(m["a"]["w"].as_integer(), Some(4));
        assert_eq!(m["b"]["z"].as_integer(), Some(3));
    }

    #[test]
    fn arrays_of_tables_merge_by_id() {
        let m = merge_tables(
            &t("[[effect]]\nid = \"a\"\nv = 1\n[[effect]]\nid = \"b\"\nv = 2"),
            &t("[[effect]]\nid = \"b\"\nv = 20\n[[effect]]\nid = \"c\"\nv = 3"),
        );
        let e = m["effect"].as_array().unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!(e[1]["v"].as_integer(), Some(20));
        assert_eq!(e[2]["id"].as_str(), Some("c"));
    }

    #[test]
    fn arrays_without_ids_are_replaced() {
        let m = merge_tables(&t("[[x]]\nv = 1\n[[x]]\nv = 2"), &t("[[x]]\nv = 3"));
        assert_eq!(m["x"].as_array().unwrap().len(), 1);
    }
}
