use super::Mapping;

mod conflicts;
mod core;
mod edge_refs;
mod field_refs;
mod groups;
mod integrity;
mod malformed;
mod ocr_fixes;
mod references;
mod top_level;

fn mapping(yaml: &str) -> Mapping {
    serde_yaml_ng::from_str(yaml).expect("test YAML is valid")
}

/// Valid policy and provider fixtures used by group-focused tests.
fn group_mapping(yaml: &str) -> Mapping {
    mapping(&format!(
        "proxies:\n  - name: a\n    type: ss\n  - name: b\n    type: ss\nproxy-providers:\n  provider-a:\n    type: http\n    url: https://a.example\n    path: ./provider-a.yaml\n  provider-b:\n    type: http\n    url: https://b.example\n    path: ./provider-b.yaml\n{yaml}"
    ))
}
