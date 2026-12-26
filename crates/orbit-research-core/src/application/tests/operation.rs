use serde_json::json;
use std::collections::HashSet;

use crate::application::{Operation, api};

fn schema(operation: Operation) -> jsonschema::JSONSchema {
    let value = serde_json::to_value(operation.definition().input_schema)
        .expect("serialize derived schema");
    jsonschema::JSONSchema::compile(&value).expect("compile derived schema")
}

#[test]
fn every_advertised_operation_has_one_exact_wire_name() {
    let tools = api::tools();
    let tools = tools.as_array().expect("tool list");
    let mut names = HashSet::new();
    assert_eq!(tools.len(), Operation::ALL.len());
    for tool in tools {
        let name = tool["name"].as_str().expect("tool name");
        assert!(names.insert(name), "duplicate tool: {name}");
        let operation: Operation = name.parse().expect("advertised name must route");
        assert_eq!(operation.as_str(), name);
        // A tagged-enum request (`Plan`) advertises `oneOf` branches instead
        // of one flat object; each branch must still deny unknown fields.
        match tool["inputSchema"]["oneOf"].as_array() {
            Some(branches) => {
                for branch in branches {
                    assert_eq!(branch["additionalProperties"], false, "{name}");
                }
            }
            None => assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{name}"),
        }
    }
    assert!("research.revise-question".parse::<Operation>().is_err());
    assert!("research.UNKNOWN".parse::<Operation>().is_err());
}

#[test]
fn check_is_a_distinct_read_only_validation_operation() {
    assert_ne!(Operation::Check, Operation::List);
    assert_eq!(Operation::Check.as_str(), "research.check");
    let description = Operation::Check.definition().description;
    assert!(description.contains("Validate the canonical corpus"));
    assert!(description.contains("base revision"));
    assert!(description.contains("without returning record bodies"));
}

#[test]
fn create_schema_tracks_defaults_kinds_and_required_fields() {
    let schema = schema(Operation::Create);
    let minimum = json!({"request_key": "capture-1", "kind": "Q", "title": "Question"});
    assert!(schema.is_valid(&minimum));
    let mut invalid = minimum.clone();
    invalid["kind"] = json!("assessment");
    assert!(!schema.is_valid(&invalid));
    for required in ["request_key", "kind", "title"] {
        let mut invalid = minimum.clone();
        invalid.as_object_mut().expect("object").remove(required);
        assert!(!schema.is_valid(&invalid), "missing {required}");
    }
    let mut invalid = minimum;
    invalid["title"] = json!("");
    assert!(!schema.is_valid(&invalid));
    invalid["title"] = json!("Question");
    invalid["root"] = json!("/another/owner");
    assert!(!schema.is_valid(&invalid));
}

#[test]
fn show_schema_requires_a_well_formed_id() {
    let schema = schema(Operation::Show);
    assert!(schema.is_valid(&json!({"id": "Q001"})));
    assert!(!schema.is_valid(&json!({"id": "nonsense"})));
    assert!(!schema.is_valid(&json!({"id": "Q1"})));
    assert!(!schema.is_valid(&json!({})));
    assert!(!schema.is_valid(&json!({"id": "Q001", "extra": true})));
}
