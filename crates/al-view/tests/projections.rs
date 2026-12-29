use al_core::load_project;
use al_hum::load_notes;
use al_view::render;
use std::path::Path;

#[test]
fn both_projections_identify_the_same_nodes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render(&project, &load_notes(&project).unwrap());
    assert_eq!(
        html.matches("data-node=\"alerts::count_high::kept\"")
            .count(),
        2
    );
    assert_eq!(html.matches("data-node=\"alerts::run::report\"").count(), 2);
}

#[test]
fn completion_only_write_is_visible_in_both_views() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/order.al");
    let project = load_project(&source).unwrap();
    let html = render(&project, &[]);
    assert_eq!(
        html.matches("data-node=\"order::snapshot::marked\"")
            .count(),
        2
    );
    assert!(html.contains("after: before"));
}

#[test]
fn note_text_is_html_escaped_without_executing_markup() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let notes = vec![al_hum::Note {
        module: "filters".into(),
        target: "module".into(),
        locale: "en".into(),
        author: "agent".into(),
        title: "<img src=x onerror=alert(1)>".into(),
        why: "Less than <script>code</script>".into(),
        revision: None,
    }];
    let html = render(&project, &notes);
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert!(!html.contains("<img src=x onerror=alert(1)>"));
    assert!(!html.contains("<script>code</script>"));
}

#[test]
fn unverified_human_explanation_is_visibly_marked() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render(&project, &load_notes(&project).unwrap());
    assert!(html.contains("Unverified explanation"), "{html}");
}

#[test]
fn flow_orders_producer_before_consumer_even_when_text_is_reversed() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    std::fs::write(&source, "agentlang 0.1;\nmodule a;\nfn identity(x: Unit) -> Unit !pure { return x; }\nfn f() -> Unit !pure { @later: Unit = identity(@earlier); @earlier: Unit = identity(unit); return @later; }\n").unwrap();
    let project = load_project(&source).unwrap();
    let html = render(&project, &[]);
    let flow = html
        .split("<ol class=\"flow\">")
        .find(|section| section.contains("data-node=\"a::f::later\""))
        .unwrap()
        .split("</ol>")
        .next()
        .unwrap();
    assert!(
        flow.find("data-node=\"a::f::earlier\"").unwrap()
            < flow.find("data-node=\"a::f::later\"").unwrap()
    );
}
