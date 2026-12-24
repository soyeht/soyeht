//! The answer to a request for the symbols of a document, in both forms the protocol allows: a tree
//! (`DocumentSymbol`), or the older flat list (`SymbolInformation`), which a server gives to a client
//! that did not say it reads the tree, and some servers give always.

use crate::{
    Error, Result,
    client::RESULT_LIMIT,
    model::{Symbol, cut, range, string},
};
use serde_json::Value;
use soyeht_protocol::FileSymbolKind;

/// The longest name of a symbol, in characters: its `maxLength` in the contract.
const NAME_CHARS: usize = 512;
/// The kinds the protocol defines are numbered from 1 to this one.
pub(crate) const LAST_KIND: u64 = 26;

/// The symbols of a document, each before the ones inside it: the first [`RESULT_LIMIT`].
pub fn symbols(value: &Value) -> Result<Vec<Symbol>> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    let mut levels = vec![list(value)?.iter()];
    while let Some(level) = levels.last_mut() {
        let Some(value) = level.next() else {
            levels.pop();
            continue;
        };
        if found.len() == RESULT_LIMIT {
            break;
        }
        found.extend(symbol(value)?);
        if let Some(children) = value.get("children").filter(|value| !value.is_null()) {
            levels.push(list(children)?.iter());
        }
    }
    Ok(found)
}

fn list(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Error::InvalidPayload("symbols"))
}

/// `None` for a symbol with a blank name, which the protocol does not allow and nobody can look for.
fn symbol(value: &Value) -> Result<Option<Symbol>> {
    let name = string(value, "name")?.ok_or(Error::InvalidPayload("symbol name"))?;
    if name.trim().is_empty() {
        return Ok(None);
    }
    // The flat form has one range, inside its location.
    let place = value.pointer("/location/range");
    let whole = value.get("range").or(place);
    let whole = range(whole.ok_or(Error::InvalidPayload("symbol range"))?)?;
    let selection_range = match value.get("selectionRange") {
        Some(selection) => range(selection)?,
        None if place.is_some() => whole,
        None => return Err(Error::InvalidPayload("symbol selection range")),
    };
    Ok(Some(Symbol {
        name: cut(name, NAME_CHARS),
        kind: kind(value.get("kind").and_then(Value::as_u64)),
        range: whole,
        selection_range,
    }))
}

/// The nearest of the kinds a client shows. A number the protocol does not define, or one it will
/// define later, is shown as a variable: the name and its place are what the person looks for.
fn kind(number: Option<u64>) -> FileSymbolKind {
    match number {
        // File, module, namespace, package.
        Some(1..=4) => FileSymbolKind::Module,
        // Class, enum, interface, struct, type parameter.
        Some(5 | 10 | 11 | 23 | 26) => FileSymbolKind::Type,
        // Method, constructor.
        Some(6 | 9) => FileSymbolKind::Method,
        // Property, field, key, enum member, event.
        Some(7 | 8 | 20 | 22 | 24) => FileSymbolKind::Property,
        // Function, operator.
        Some(12 | 25) => FileSymbolKind::Function,
        // Variable, constant, and the values: string, number, boolean, array, object, null.
        _ => FileSymbolKind::Variable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Position;
    use serde_json::json;

    fn at(line: u32) -> Value {
        json!({"start":{"line":line,"character":2},"end":{"line":line,"character":5}})
    }

    fn nested(name: &str, line: u32, children: Value) -> Value {
        json!({"name":name,"kind":5,"range":at(line),"selectionRange":at(line),"children":children})
    }

    fn names(value: &Value) -> Vec<String> {
        let found = symbols(value).unwrap();
        found.into_iter().map(|symbol| symbol.name).collect()
    }

    #[test]
    fn a_tree_is_read_with_each_symbol_before_the_ones_inside_it() {
        let inner = nested("inner", 2, json!([nested("deep", 3, Value::Null)]));
        let tree = json!([
            nested("outer", 1, json!([inner, nested("last", 4, json!([]))])),
            nested("next", 5, json!([]))
        ]);
        assert_eq!(names(&tree), ["outer", "inner", "deep", "last", "next"]);
    }

    #[test]
    fn the_flat_form_is_at_the_range_of_its_location() {
        let flat = json!([{"name":"main","kind":12,"containerName":"module","deprecated":false,
            "location":{"uri":"file:///workspace/main.rs","range":at(7)}}]);
        let found = symbols(&flat).unwrap();
        let start = Position {
            line: 7,
            character: 2,
        };
        assert_eq!(found[0].kind, FileSymbolKind::Function);
        assert_eq!(
            (found[0].range.start, found[0].selection_range.start),
            (start, start)
        );
    }

    #[test]
    fn a_kind_the_protocol_does_not_define_does_not_refuse_the_list() {
        let mut values: Vec<_> = [0, LAST_KIND + 1, 9_999]
            .map(|kind| json!({"name":"it","kind":kind,"range":at(1),"selectionRange":at(1)}))
            .into();
        values.push(json!({"name":"it","range":at(1),"selectionRange":at(1)}));
        let found = symbols(&json!(values)).unwrap();
        assert_eq!(found.len(), 4);
        assert!(
            found
                .iter()
                .all(|symbol| symbol.kind == FileSymbolKind::Variable)
        );
    }

    #[test]
    fn a_long_name_is_cut_and_a_blank_one_leaves_what_is_inside_it() {
        let blank = nested(" ", 1, json!([nested("inside", 2, json!([]))]));
        let long = nested(&"é".repeat(NAME_CHARS + 1), 3, json!([]));
        let cut = format!("{}…", "é".repeat(NAME_CHARS - 1));
        assert_eq!(names(&json!([blank, long])), ["inside", &cut]);
    }

    #[test]
    fn a_long_list_keeps_its_first_symbols_also_when_they_are_inside_others() {
        let many = |from: usize| -> Vec<_> {
            let values = from..from + RESULT_LIMIT;
            values
                .map(|index| nested(&index.to_string(), 1, json!([])))
                .collect()
        };
        let last = (RESULT_LIMIT - 1).to_string();
        let found = names(&json!(
            many(0)
                .into_iter()
                .chain(many(RESULT_LIMIT))
                .collect::<Vec<_>>()
        ));
        assert_eq!((found.len(), found.last()), (RESULT_LIMIT, Some(&last)));
        let found = names(&json!([
            nested("outer", 1, json!(many(0))),
            nested("next", 2, json!([]))
        ]));
        assert_eq!((found.len(), found[0].as_str()), (RESULT_LIMIT, "outer"));
        assert!(!found.contains(&"next".to_owned()));
    }

    #[test]
    fn no_answer_is_an_empty_list_and_a_symbol_without_a_place_is_refused() {
        assert_eq!(symbols(&Value::Null).unwrap(), []);
        for value in [
            json!({}),
            json!([{"name":"main","kind":12}]),
            json!([{"name":"main","kind":12,"range":at(1)}]),
        ] {
            assert!(symbols(&value).is_err(), "{value}");
        }
    }
}
