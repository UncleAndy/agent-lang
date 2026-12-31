use al_core::{load_project, project_snapshot};
use al_hum::load_notes;
use al_view::{PresentationLayout, render_with_layout};
use std::path::Path;

#[test]
fn rendering_uses_independent_flow_and_data_positions_for_the_same_node() {
    let project_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&project_path).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let layout = PresentationLayout::parse_json(
        r#"{"schema":1,"positions":{"flow":{"alerts::run::report":{"x":111,"y":222}},"data":{"alerts::run::report":{"x":333,"y":444}}}}"#,
    )
    .unwrap();

    let html = render_with_layout(&project, &snapshot, &load_notes(&project).unwrap(), &layout);

    assert!(html.contains(
        "data-layout-projection=\"flow\" data-layout-address=\"alerts::run::report\" data-layout-x=\"111\" data-layout-y=\"222\""
    ));
    assert!(html.contains(
        "data-layout-projection=\"data\" data-layout-address=\"alerts::run::report\" data-layout-x=\"333\" data-layout-y=\"444\""
    ));
}

#[test]
fn default_layout_places_flow_nodes_in_a_readable_top_down_sequence() {
    let project_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&project_path).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let html = render_with_layout(
        &project,
        &snapshot,
        &load_notes(&project).unwrap(),
        &PresentationLayout::default(),
    );

    let first = html
        .find("data-layout-projection=\"flow\" data-layout-address=\"alerts::run::batch\"")
        .unwrap();
    let second = html
        .find("data-layout-projection=\"flow\" data-layout-address=\"alerts::run::report\"")
        .unwrap();
    assert!(
        first < second,
        "dependency order should read from top to bottom"
    );
    assert!(html[first..].contains("data-layout-x=\"40\" data-layout-y=\"40\""));
    assert!(html[second..].contains("data-layout-x=\"40\" data-layout-y=\"220\""));
}

#[test]
fn every_graph_node_has_independently_movable_flow_and_data_views() {
    let project_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&project_path).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let html = render_with_layout(
        &project,
        &snapshot,
        &load_notes(&project).unwrap(),
        &PresentationLayout::default(),
    );

    for module in project.modules.values() {
        for body in &module.bodies {
            for node in &body.nodes {
                let address = format!("{}::{}::{}", module.name, body.function, node.id);
                for projection in ["flow", "data"] {
                    assert!(html.contains(&format!(
                        "data-layout-projection=\"{projection}\" data-layout-address=\"{address}\""
                    )));
                }
            }
        }
    }
    let graph_markup = html.split("</main>").next().unwrap();
    assert_eq!(
        graph_markup.matches("data-layout-handle").count(),
        graph_markup.matches("data-layout-address=").count()
    );
}

#[test]
fn overview_nodes_accept_saved_positions_in_the_presentation_sidecar() {
    let project_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&project_path).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let layout = PresentationLayout::parse_json(
        r#"{"schema":1,"positions":{"overview":{"alerts::run":{"x":501,"y":307}}}}"#,
    )
    .unwrap();

    let html = render_with_layout(&project, &snapshot, &load_notes(&project).unwrap(), &layout);

    assert!(html.contains(
        "data-layout-projection=\"overview\" data-layout-address=\"alerts::run\" data-layout-x=\"501\" data-layout-y=\"307\""
    ));
}

#[test]
fn return_barrier_can_be_moved_as_a_control_flow_node() {
    let project_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&project_path).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let layout = PresentationLayout::parse_json(
        r#"{"schema":1,"positions":{"flow":{"alerts::run::@return":{"x":777,"y":888}}}}"#,
    )
    .unwrap();

    let html = render_with_layout(&project, &snapshot, &load_notes(&project).unwrap(), &layout);

    assert!(html.contains(
        "data-layout-projection=\"flow\" data-layout-address=\"alerts::run::@return\" data-layout-x=\"777\" data-layout-y=\"888\""
    ));
    assert!(html.contains(
        "data-layout-address=\"alerts::run::@return\" data-layout-x=\"777\" data-layout-y=\"888\" style=\"--node-x:777px;--node-y:888px\"><button class=\"node-move\""
    ));
}

#[test]
fn presentation_layout_round_trips_stale_addresses_without_dropping_them() {
    let layout = PresentationLayout::parse_json(
        r#"{"schema":1,"positions":{"flow":{"alerts::old::removed":{"x":12,"y":34}}}}"#,
    )
    .unwrap();

    let restored = PresentationLayout::parse_json(&layout.to_json()).unwrap();

    assert_eq!(
        restored.position("flow", "alerts::old::removed"),
        Some(&al_view::Position { x: 12.0, y: 34.0 })
    );
}

#[test]
fn presentation_layout_rejects_coordinates_outside_supported_canvas_bounds() {
    let source = r#"{"schema":1,"positions":{"flow":{"a::f::n":{"x":-1,"y":2}}}}"#;

    let error = PresentationLayout::parse_json(source).unwrap_err();

    assert!(error.contains("x outside 0..=100000"));
}
