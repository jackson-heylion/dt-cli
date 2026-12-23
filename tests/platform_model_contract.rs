//! 在跨层模型中检查字段的语法树，动态 JSON 解析仍在传输边界完成。
use syn::visit::{self, Visit};

struct ModelFields;

impl<'ast> Visit<'ast> for ModelFields {
    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        assert!(
            !matches!(ident.to_string().as_str(), "reqwest" | "clap" | "tokio"),
            "协议模型不得依赖传输层或命令行框架：{ident}"
        );
    }

    fn visit_type_path(&mut self, path: &'ast syn::TypePath) {
        let name = &path.path.segments.last().unwrap().ident;
        assert!(
            !matches!(
                name.to_string().as_str(),
                "Value" | "HashMap" | "BTreeMap" | "Map"
            ),
            "跨层字段应使用具名结构，检测到 {name}"
        );
        visit::visit_type_path(self, path);
    }

    fn visit_item_fn(&mut self, _: &'ast syn::ItemFn) {}
    fn visit_item_impl(&mut self, _: &'ast syn::ItemImpl) {}
}

#[test]
fn platform_contracts_use_named_types_including_inside_collections() {
    for source in [
        include_str!("../src/interface/request.rs"),
        include_str!("../src/platform/contract.rs"),
        include_str!("../src/platform/input_model.rs"),
        include_str!("../src/platform/model.rs"),
        include_str!("../src/platform/jobs/model.rs"),
        include_str!("../src/platform/writes/model.rs"),
        include_str!("../src/platform/management/model.rs"),
        include_str!("../src/platform/management/query_model.rs"),
    ] {
        ModelFields.visit_file(&syn::parse_file(source).unwrap());
    }
}

#[test]
#[should_panic(expected = "跨层字段应使用具名结构")]
fn nested_dynamic_payload_is_rejected() {
    let model = syn::parse_file("struct Page { rows: Vec<Option<serde_json::Value>> }").unwrap();
    ModelFields.visit_file(&model);
}

#[test]
#[should_panic(expected = "协议模型不得依赖")]
fn aliased_transport_dependency_is_rejected() {
    let model =
        syn::parse_file("use reqwest::Response as Reply; struct Row { raw: Reply }").unwrap();
    ModelFields.visit_file(&model);
}
