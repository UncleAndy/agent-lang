use al_core::{load_project, project_snapshot};
use al_hum::load_notes;
use al_view::{port_identity, render};
use std::path::Path;

#[test]
fn data_projection_shows_execution_regions_and_scalar_transfer() {
    let (_root, project) = transfer_project(SCALAR_RELATIONAL_SOURCE, SCALAR_COMPUTE_SOURCE);
    let snapshot = project_snapshot(&project).unwrap();
    let html = render(&project, &snapshot, &[]);

    assert!(html.contains("data-domain=\"relational\""));
    assert!(html.contains("data-domain=\"compute\""));
    assert!(html.contains("data-transfer-kind=\"scalar-result\""));
    assert!(html.contains("data-source=\"app::run::count\""));
    assert!(html.contains("data-from=\"rel::query\""));
    assert!(html.contains("data-to=\"app::run\""));
    assert!(html.contains("data-transfer-type=\"Result&lt;U64, Unit&gt;\""));
}

#[test]
fn data_projection_distinguishes_materialized_rows_transfer() {
    let (_root, project) = transfer_project(ROWS_RELATIONAL_SOURCE, ROWS_COMPUTE_SOURCE);
    let snapshot = project_snapshot(&project).unwrap();
    let html = render(&project, &snapshot, &[]);

    assert!(html.contains("data-transfer-kind=\"materialized-rows\""));
    assert!(html.contains("data-source=\"rel::query::rows\""));
    assert!(html.contains("data-from=\"rel::query\""));
    assert!(html.contains("data-to=\"app::run\""));
    assert!(html.contains("data-transfer-type=\"Result&lt;List&lt;U64&gt;, Unit&gt;\""));
}

fn transfer_project(
    relational_source: &str,
    compute_source: &str,
) -> (tempfile::TempDir, al_core::Project) {
    let root = tempfile::tempdir().unwrap();
    let source_root = root.path().join("src");
    std::fs::create_dir_all(&source_root).unwrap();
    std::fs::write(
        root.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(source_root.join("rel.al"), relational_source).unwrap();
    std::fs::write(source_root.join("app.al"), compute_source).unwrap();
    let project = load_project(root.path()).unwrap();
    (root, project)
}

const SCALAR_RELATIONAL_SOURCE: &str = r#"agentlang 0.2;
module rel;
external insert() -> Result<U64, Unit> !{write(rows)} stable once;
fn query() -> Result<U64, Unit> !{write(rows)} domain relational {
    @count: Result<U64, Unit> = rel::insert();
    return @count;
}
"#;

const SCALAR_COMPUTE_SOURCE: &str = r#"agentlang 0.2;
module app;
fn run() -> Result<U64, Unit> !{write(rel::rows)} {
    @count: Result<U64, Unit> = rel::query() transfer scalar;
    return @count;
}
"#;

const ROWS_RELATIONAL_SOURCE: &str = r#"agentlang 0.2;
module rel;
external collect() -> Result<List<U64>, Unit> !{read(rows)} stable once;
fn query() -> Result<List<U64>, Unit> !{read(rows)} domain relational {
    @rows: Result<List<U64>, Unit> = rel::collect();
    return @rows;
}
"#;

const ROWS_COMPUTE_SOURCE: &str = r#"agentlang 0.2;
module app;
fn run() -> Result<List<U64>, Unit> !{read(rel::rows)} {
    @rows: Result<List<U64>, Unit> = rel::query();
    return @rows;
}
"#;

#[test]
fn details_mode_contains_exact_source_for_every_declaration() {
    let source_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/order.al");
    let project = load_project(&source_path).unwrap();
    let module = &project.modules["order"];
    let html = render_project(&project, &[]);
    for signature in module.functions.iter().chain(&module.external) {
        let exact_source =
            &module.source_text[signature.source_span.byte_start..signature.source_span.byte_end];
        let expected = format!(
            "<pre class=\"technical source\"><code>{}</code></pre>",
            escaped_for_test(exact_source)
        );
        assert!(
            html.contains(&expected),
            "missing source for {}",
            signature.name
        );
    }
}

#[test]
fn typed_ports_are_keyboard_selectable_navigation_anchors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("class=\"port-select\" type=\"button\""));
    assert!(html.contains("data-select-port=\"alerts::count_high::parameter:0\""));
    assert!(html.contains("let selectedPort=null"));
    assert!(html.contains("selectedPort=portButton"));
    assert!(html.contains("if(target)navigateTo(target.id)"));
}

#[test]
fn initial_hash_restores_saved_view_or_infers_data_projection_for_ports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("const initialAnchor=location.hash.slice(1);"));
    assert!(
        html.contains(
            "const initialState=history.state?.anchor===initialAnchor?history.state:null;"
        )
    );
    assert!(html.contains("initialTarget?.matches('[data-port]')"));
    assert!(html.contains("restoreRouteView(routeViews[routeIndex],initialAnchor);"));
    assert!(html.contains("routeStateIndex<routeAnchors.length"));
    assert!(html.contains("routeAnchors[routeStateIndex]===event.state.anchor"));
}

#[test]
fn both_projections_identify_the_same_nodes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());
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
    let html = render_project(&project, &[]);
    let body = project.modules["order"]
        .bodies
        .iter()
        .find(|body| body.function == "snapshot")
        .unwrap();
    assert_eq!(body.return_expression, "@before");
    assert!(!body.return_expression.contains("@marked"));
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
    let html = render_project(&project, &notes);
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert!(!html.contains("<img src=x onerror=alert(1)>"));
    assert!(!html.contains("<script>code</script>"));
}

#[test]
fn verified_human_explanations_are_not_marked_unverified() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let notes = load_notes(&project).unwrap();
    let html = render_project(&project, &notes);

    assert!(!html.contains("Unverified explanation"));
}

#[test]
fn stale_human_explanation_is_marked_stale() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let notes = vec![al_hum::Note {
        module: "filters".into(),
        target: "module".into(),
        locale: "en".into(),
        author: "agent".into(),
        title: "Old explanation".into(),
        why: "This note belongs to an earlier module revision.".into(),
        revision: Some("fnv1a64:0000000000000000".into()),
    }];
    let html = render_project(&project, &notes);

    assert!(html.contains("Stale explanation"));
    assert!(!html.contains("Unverified explanation"));
}

#[test]
fn unverified_human_explanation_is_visibly_marked() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let notes = vec![al_hum::Note {
        module: "filters".into(),
        target: "module".into(),
        locale: "en".into(),
        author: "agent".into(),
        title: "Explanation without a revision".into(),
        why: "This note has not been tied to a source revision.".into(),
        revision: None,
    }];
    let html = render_project(&project, &notes);

    assert!(html.contains("Unverified explanation"));
    assert!(!html.contains("Stale explanation"));
}

#[test]
fn flow_orders_producer_before_consumer_even_when_text_is_reversed() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    std::fs::write(&source, "agentlang 0.1;\nmodule a;\nfn identity(x: Unit) -> Unit !pure { return x; }\nfn f() -> Unit !pure { @later: Unit = identity(@earlier); @earlier: Unit = identity(unit); return @later; }\n").unwrap();
    let project = load_project(&source).unwrap();
    let html = render_project(&project, &[]);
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

#[test]
fn exported_edges_match_snapshot_kinds_and_endpoints_for_every_example() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples");
    for name in ["alerts.al", "euclid.al", "order.al", "peak.al"] {
        assert_project_edges_exported(&examples.join(name));
    }
    assert_project_edges_exported(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts"),
    );
}

#[test]
fn flow_projection_draws_visible_directed_edges_between_nodes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("<svg class=\"graph-links\""));
    assert!(html.contains(
        "data-edge-kind=\"data\" data-from=\"alerts::run::batch\" data-to=\"alerts::run::report\""
    ));
    assert!(html.contains("marker-end=\"url(#graph-arrow"));
    assert!(html.contains("drawGraphEdges();"));
}

#[test]
fn every_diagram_owns_its_detail_mode_and_edges_are_not_hidden_by_nodes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("<section class=\"project-overview\" data-graph-mode=\"prose\""));
    assert!(html.contains(
        "<div class=\"graph-diagram\" data-graph-mode=\"prose\" data-diagram-projection=\"flow\">"
    ));
    assert!(html.contains(
        "<div class=\"graph-diagram\" data-graph-mode=\"prose\" data-diagram-projection=\"data\">"
    ));
    assert!(html.contains("data-set-mode=\"details\""));
    let global_nav = html
        .split("<nav aria-label=\"Управление графом\">")
        .nth(1)
        .unwrap()
        .split("</nav>")
        .next()
        .unwrap();
    assert!(!global_nav.contains("data-set-mode"));
    assert!(html.contains("[data-graph-mode=\"details\"] .technical{display:block}"));
    assert!(html.contains(".graph-links{position:absolute;z-index:2"));
    assert!(!html.contains("min-width:840px"));
}

#[test]
fn project_overview_explains_what_the_application_does() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    let description = html
        .split("<section class=\"project-description\"")
        .nth(1)
        .expect("project-level description should be present")
        .split("</section>")
        .next()
        .unwrap();
    assert!(description.contains("Что делает приложение"));
    assert!(description.contains("Подсчёт и публикация"));
    assert!(description.contains("Сначала читаем данные"));
}

#[test]
fn external_operations_explain_their_effect_and_unbound_provider() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &[]);
    let external = html
        .split_once("data-scope-anchor=\"function-616c65727473-6c6f6164\"")
        .expect("load declaration should have a stable viewer anchor")
        .1
        .split("</details>")
        .next()
        .unwrap();

    assert!(external.contains("class=\"external-contract prose\""));
    assert!(external.contains("Читает ресурс «samples»"));
    assert!(external.contains("Результат может быть успешным или ошибочным"));
    assert!(external.contains("Провайдер не привязан"));
}

#[test]
fn external_operation_blocks_name_their_declared_resource_action() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &[]);

    for (address, title) in [
        ("alerts::run::batch", "Получить данные из «samples»"),
        ("alerts::publish::saved", "Записать данные в «summary»"),
    ] {
        let marker = format!(r#"data-node="{address}""#);
        let position = html
            .find(&marker)
            .expect("the external call should be rendered");
        let start = html[..position].rfind("<li ").unwrap();
        let node = html[start..].split("</li>").next().unwrap();

        assert!(
            node.contains("Внешняя операция"),
            "missing external operation badge for {address}: {node}"
        );
        let title_element = node
            .split("aria-controls=")
            .nth(1)
            .and_then(|markup| markup.split_once('>').map(|(_, title)| title))
            .and_then(|markup| markup.split_once("</button>").map(|(title, _)| title))
            .expect("the external call should have a selectable title");
        assert!(
            title_element.contains(title),
            "external call {address} should be titled by its declared effect: {title_element}"
        );
        assert!(!title_element.contains("Внешняя операция"));
    }
}

#[test]
fn selecting_a_graph_node_offers_its_exact_source_in_the_inspector() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &[]);

    assert!(html.contains("id=\"inspector-show-source\""));
    assert!(html.contains("Показать исходный код блока"));
    assert!(html.contains("data-select-node=\"filters::high::above\" data-selection-rationale=\""));
    assert!(html.contains("data-selection-source=\"@above: Bool = core::gt(x, 10u64);\""));
    assert!(html.contains("id=\"inspector-source\""));
}

#[test]
fn graph_blocks_are_visually_classified_by_operation_kind() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &[]);

    for (address, kind, label) in [
        ("filters::high::above", "decision", "Условие"),
        (
            "alerts::run::batch",
            "external-operation",
            "Внешняя операция",
        ),
        ("alerts::run::report", "branch", "Ветвление"),
        ("alerts::publish::count", "function-call", "Вызов функции"),
        ("alerts::count_high::kept", "collection", "Коллекция"),
        ("alerts::propagate::failure", "result", "Результат"),
    ] {
        let marker = format!("data-node=\"{address}\"");
        let node_position = html
            .find(&marker)
            .expect("the fixture node should be rendered");
        let node_start = html[..node_position].rfind("<li ").unwrap();
        let node = html[node_start..].split("</li>").next().unwrap();
        assert!(
            node.contains(&format!("data-node-kind=\"{kind}\"")),
            "unexpected kind for {address}: {node}"
        );
        assert!(
            node.contains(&format!("class=\"node-kind\">{label}</span>")),
            "missing kind label for {address}: {node}"
        );
    }
    assert!(html.contains(".node-decision{border-radius:2rem!important"));
    assert!(html.contains(".node-branch{border-radius:0!important"));
    assert!(html.contains(".node-external-operation{border-top:4px double"));
    let overview = html
        .split("class=\"project-overview-graph\"")
        .nth(1)
        .unwrap();
    let external_position = overview.find("data-node=\"alerts::load\"").unwrap();
    let external_start = overview[..external_position].rfind("<li ").unwrap();
    let global_external = overview[external_start..].split("</li>").next().unwrap();
    assert!(global_external.contains("data-node-kind=\"external-operation\""));
    assert!(global_external.contains("class=\"node-kind\">Внешняя операция</span>"));
    assert!(global_external.contains("Читает ресурс «samples»"));
    assert!(global_external.contains("Получить данные из «samples»"));
}

#[test]
fn project_opens_on_a_global_call_graph_with_drillable_function_nodes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let html = render(&project, &snapshot, &load_notes(&project).unwrap());

    assert!(html.contains("Проектная карта вызовов"));
    assert!(html.contains("data-layout-stage=\"overview\""));
    assert!(html.contains("data-node=\"alerts::run\""));
    assert!(html.contains("data-node=\"alerts::count_high\""));
    assert!(html.contains("data-edge-kind=\"call\" data-from=\"alerts::run\""));
    assert!(html.contains(
        "data-edge-kind=\"call\" data-from=\"alerts::count_high\" data-to=\"filters::high\" data-returns-value=\"true\" marker-start=\"url(#graph-arrow-overview-call-start)\""
    ));
    assert!(html.contains("data-drill-target=\"function-616c65727473-72756e\""));
}

#[test]
fn missing_human_notes_use_truthful_russian_fallbacks_not_empty_placeholders() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &[]);

    assert!(!html.contains("Description unavailable"));
    assert!(!html.contains("No current explanation is available."));
    assert!(html.contains("Обработать результат вызова"));
    assert!(html.contains("Сформировать ошибочный результат"));
    assert!(html.contains("Отфильтровать элементы списка; Получить длину списка"));
    assert!(html.contains("Число входных значений: 1; дополнительных обработчиков: 1."));
    let overview = html
        .split("class=\"project-overview-graph\"")
        .nth(1)
        .unwrap()
        .split("</ol>")
        .next()
        .unwrap();
    let count_high = overview
        .split("data-node=\"alerts::count_high\"")
        .nth(1)
        .unwrap()
        .split("</li>")
        .next()
        .unwrap();
    let title = count_high
        .split("data-drill-on-click=\"true\" aria-controls=\"graph-inspector\">")
        .nth(1)
        .unwrap()
        .split("</button>")
        .next()
        .unwrap();
    assert!(!title.contains("Функция программы"));
    assert!(title.contains("Отфильтровать элементы списка"));
    assert!(title.contains("Получить длину списка"));
}

#[test]
fn generated_prose_fallbacks_do_not_leak_raw_symbols_or_types() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &[]);
    let prose = html
        .split("class=\"prose\">")
        .skip(1)
        .filter_map(|element| element.split_once("</").map(|(text, _)| text));

    for text in prose {
        assert!(!text.contains("::"), "raw symbol in prose: {text}");
        assert!(!text.contains("alerts"), "raw module name in prose: {text}");
        assert!(
            !text.contains("filters"),
            "raw module name in prose: {text}"
        );
        assert!(!text.contains("U64"), "raw type in prose: {text}");
        assert!(!text.contains("Result<"), "raw type in prose: {text}");
        assert!(!text.contains("read("), "raw effect in prose: {text}");
        assert!(!text.contains('@'), "raw node reference in prose: {text}");
    }
}

#[test]
fn flow_projection_shows_execution_order_and_data_connection_legend() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("class=\"graph-legend\""));
    assert!(html.contains("Сплошная линия"));
    assert!(html.contains("пунктирная линия"));
    assert!(html.contains("стрелка показывает направление вызова"));
    assert!(html.contains("две стрелки — значение возвращается вызывающей функции"));
}

fn assert_project_edges_exported(path: &Path) {
    let project = load_project(path).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());
    assert!(!snapshot.edges.is_empty());
    for edge in &snapshot.edges {
        assert_edge_exported(&html, edge);
    }
}

fn assert_edge_exported(html: &str, edge: &al_core::SnapshotEdge) {
    let function = format!("{}::{}", edge.function.module_path, edge.function.function);
    let marker = format!(
        "<li class=\"edge\" data-edge-kind=\"{}\" data-function=\"{}\" data-from=\"{}\" data-to=\"{}\">",
        edge_kind_name(edge.kind),
        escaped_for_test(&function),
        escaped_for_test(&edge.from),
        escaped_for_test(&edge.to)
    );
    assert_eq!(html.matches(&marker).count(), 1, "{marker}");
}

fn edge_kind_name(kind: al_core::SnapshotEdgeKind) -> &'static str {
    match kind {
        al_core::SnapshotEdgeKind::Data => "data",
        al_core::SnapshotEdgeKind::Completion => "completion",
        al_core::SnapshotEdgeKind::ReturnBarrier => "return-barrier",
        al_core::SnapshotEdgeKind::Invocation => "invocation",
        al_core::SnapshotEdgeKind::Callback => "callback",
    }
}

#[test]
fn flow_projection_shows_return_barrier_after_its_last_node() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());
    let flow = html
        .split("<ol class=\"flow\">")
        .find(|section| section.contains("data-node=\"alerts::run::report\""))
        .unwrap()
        .split("</ol>")
        .next()
        .unwrap();

    let report = flow.find("data-node=\"alerts::run::report\"").unwrap();
    let barrier = flow
        .find("class=\"return-barrier graph-node node-return\"")
        .unwrap();
    assert!(barrier > report);
    assert!(flow.contains("data-function=\"alerts::run\""));
}

#[test]
fn collapsed_summaries_show_human_titles_and_purposes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    let module_summary = html
        .split("<details class=\"module\"")
        .nth(1)
        .unwrap()
        .split("</summary>")
        .next()
        .unwrap();
    assert!(module_summary.contains("Подсчёт и публикация"));
    assert!(module_summary.contains("Сначала читаем данные"));

    let function_summary = html
        .split("<details class=\"function\"")
        .skip(1)
        .find(|section| section.contains("Подсчитать значения выше порога"))
        .unwrap()
        .split("</summary>")
        .next()
        .unwrap();
    assert!(function_summary.contains("Подсчитать значения выше порога"));
    assert!(function_summary.contains("Применяем правило из соседнего модуля"));
}

#[test]
fn typed_ports_belong_to_the_dataflow_projection() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("<ul class=\"ports data technical\""));
    assert!(html.contains("body[data-projection=\"flow\"] .data"));
}

#[test]
fn callback_slots_are_not_rendered_as_direct_calls() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let html = render(&project, &snapshot, &load_notes(&project).unwrap());

    let callback = snapshot
        .callback_slots
        .iter()
        .find(|callback| callback.target == "filters::high")
        .expect("split fixture has a resolved filters::high callback");
    assert_eq!(callback.call_site.node_id, "kept");
    assert_eq!(
        html.matches("data-callback-target=\"filters::high\"")
            .count(),
        1
    );
    assert!(html.contains("data-edge-kind=\"callback\""));
    assert!(html.contains("data-call-site=\"alerts::count_high::kept\""));
    assert!(html.contains("data-call-site-id=\"node-616c65727473-636f756e745f68696768-6b657074\""));
    assert!(html.contains("data-callback-link=\"filters::high\""));
    assert!(html.contains("href=\"#function-66696c74657273-68696768\""));
    assert!(html.contains("id=\"function-66696c74657273-68696768\""));
}

#[test]
fn direct_calls_link_to_local_and_external_declarations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("data-call-link=\"alerts::count_high\""));
    assert!(html.contains("href=\"#function-616c65727473-636f756e745f68696768\""));
    assert!(html.contains("id=\"function-616c65727473-636f756e745f68696768\""));
    assert!(html.contains("data-call-link=\"alerts::save\""));
    assert!(html.contains("href=\"#function-616c65727473-73617665\""));
}

#[test]
fn search_control_is_accessible_and_filters_graph_symbols_and_notes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("id=\"graph-search\" type=\"search\""));
    assert!(html.contains("aria-label=\"Поиск по названию или символу\""));
    assert!(html.contains("id=\"search-status\" role=\"status\""));
    assert!(html.contains("search.addEventListener('input'"));
    assert!(html.contains("node.hidden = Boolean"));
}

#[test]
fn search_matches_typed_port_symbols() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("for(const port of fn.querySelectorAll('[data-port]'))"));
    assert!(html.contains("port.dataset.port"));
    assert!(html.contains("if(matches)symbolMatch=true"));
}

#[test]
fn function_links_preserve_the_call_site_in_browser_history() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    let call_site = "node-616c65727473-636f756e745f68696768-6b657074";
    let data_call_site = "node-data-616c65727473-636f756e745f68696768-6b657074";
    assert!(html.contains(&format!("id=\"{call_site}\"")));
    assert!(html.contains(&format!("id=\"{data_call_site}\"")));
    assert!(html.contains(&format!("data-call-site-id=\"{call_site}\"")));
    assert!(html.contains(&format!("data-call-site-data-id=\"{data_call_site}\"")));
    assert!(html.contains("window.addEventListener('popstate'"));
    assert!(html.contains("history.replaceState"));
    assert!(html.contains("history.pushState"));
    assert!(html.contains("restoreLocation"));
}

#[test]
fn browser_history_restores_the_inspector_to_its_node_or_function_anchor() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("function selectInspectorFromAnchor(anchor)"));
    assert!(html.contains("selectInspectorFromAnchor(anchor)"));
    assert!(html.contains("selectFunction(functionScope)"));
    assert!(html.contains("selectedButton=nodeButton"));
}

#[test]
fn missing_browser_history_target_is_reported_as_a_stale_location() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("function showStaleLocation(anchor)"));
    assert!(html.contains("if(!target){showStaleLocation(anchor);return;}"));
    assert!(html.contains("Stale graph location"));
    assert!(html.contains("This location is no longer present in the current graph."));
    assert!(html.contains("staleAnchor"));
}

#[test]
fn browser_route_exposes_clickable_accessible_breadcrumbs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("id=\"graph-breadcrumbs\""));
    assert!(html.contains("aria-label=\"Navigation breadcrumb\""));
    assert!(html.contains("function updateBreadcrumbs()"));
    assert!(html.contains("history.go(index-routeIndex)"));
    assert!(html.contains("breadcrumbLabel(target,anchor)"));
}

#[test]
fn browser_history_restores_the_projection_saved_for_each_route_entry() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("let routeProjections=[]"));
    assert!(html.contains("routeProjections.push(document.body.dataset.projection)"));
    assert!(html.contains("routeProjections[routeIndex]=event.state.projection"));
    assert!(html.contains("restoreProjection(view.projection??routeProjections[routeIndex])"));
}

#[test]
fn browser_history_serializes_and_restores_the_route_stack() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("function routeHistoryState(anchor,index)"));
    assert!(html.contains("routeAnchors:[...routeAnchors]"));
    assert!(html.contains("routeProjections:[...routeProjections]"));
    assert!(html.contains("routeViews:routeViews.map(view=>view?{...view}:view)"));
    assert!(html.contains("routeAnchors=[...event.state.routeAnchors]"));
    assert!(html.contains(
        "history.replaceState(routeHistoryState(routeAnchors[previousIndex],previousIndex)"
    ));
}

#[test]
fn route_history_restores_scroll_and_expanded_scopes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("history.scrollRestoration='manual'"));
    assert!(html.contains("function saveCurrentRouteView()"));
    assert!(html.contains("function restoreRouteView(state,anchor)"));
    assert!(html.contains("window.scrollTo(view.scrollX??0,view.scrollY??0)"));
    assert!(html.contains("data-scope-anchor=\""));
    assert!(html.contains("view.expanded??[]"));
}

#[test]
fn rendered_markup_omits_rust_continuation_backslashes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    let continuation = format!("{}{}", '\\', '\n');
    assert!(!html.contains(&format!("</button>{continuation}")));
    assert!(!html.contains(&format!("</small>{continuation}")));
}

#[test]
fn route_restoration_moves_keyboard_focus_to_its_anchor() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("focusTarget?.focus({preventScroll:true})"));
    assert!(html.contains("target.matches('[data-port]')"));
}

#[test]
fn call_nodes_support_keyboard_and_double_click_drill_down() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("data-drill-target=\"function-616c65727473-636f756e745f68696768\""));
    assert!(html.contains("event.key==='Enter'&&button.dataset.drillTarget"));
    assert!(html.contains("button.addEventListener('dblclick'"));
    assert!(html.contains("replaceCurrentRoute(callSite)"));
}

#[test]
fn node_selection_opens_a_mode_aware_accessible_inspector() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("id=\"graph-inspector\""));
    assert!(html.contains("aria-live=\"polite\""));
    assert!(html.contains("id=\"inspector-title\""));
    assert!(html.contains("id=\"inspector-rationale\""));
    assert!(html.contains("id=\"inspector-technical\" class=\"technical\" hidden"));
    assert!(html.contains("data-select-node=\"alerts::count_high::kept\""));
    assert!(html.contains("inspectorDiagram()?.dataset.graphMode!=='details'"));
    assert!(html.contains("class=\"node-select\" type=\"button\""));
}

#[test]
fn viewer_exposes_accessible_up_back_and_forward_controls() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let html = render_project(&project, &load_notes(&project).unwrap());

    assert!(html.contains("id=\"graph-up\""));
    assert!(html.contains("aria-label=\"Up to containing scope\""));
    assert!(html.contains("id=\"graph-back\""));
    assert!(html.contains("id=\"graph-forward\""));
    assert!(html.contains("id=\"module-616c65727473\""));
    assert!(html.contains("history.back()"));
    assert!(html.contains("history.forward()"));
    assert!(html.contains("routeAnchors"));
}

#[test]
fn exports_stable_node_identity_for_every_published_example() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples");
    for name in ["alerts.al", "euclid.al", "order.al", "peak.al"] {
        assert_project_node_identities(&examples.join(name));
    }
    assert_project_node_identities(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts"),
    );
}

#[test]
fn exports_stable_typed_port_identity_for_every_published_example() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples");
    for name in ["alerts.al", "euclid.al", "order.al", "peak.al"] {
        assert_project_port_identities(&examples.join(name));
    }
    assert_project_port_identities(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts"),
    );
}

fn assert_project_port_identities(path: &Path) {
    let project = load_project(path).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let html = render(&project, &snapshot, &load_notes(&project).unwrap());
    for port in snapshot.ports.values() {
        assert_port_exported(&html, port);
    }
}

fn assert_port_exported(html: &str, port: &al_core::TypedPort) {
    let identity = port_identity(&port.address);
    let escaped_identity = escaped_for_test(&identity);
    let expected_type = escaped_for_test(port.type_name.as_deref().unwrap_or("unknown"));
    let marker = format!(
        r#"data-port="{}" data-port-type="{}"><button class="port-select" type="button" data-select-port="{}" aria-controls="graph-inspector" aria-pressed="false">{}: {}</button></li>"#,
        escaped_identity, expected_type, escaped_identity, escaped_identity, expected_type
    );
    assert_eq!(html.matches(&marker).count(), 1, "{identity}");
}

fn escaped_for_test(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn render_project(project: &al_core::Project, notes: &[al_hum::Note]) -> String {
    let snapshot = project_snapshot(project).unwrap();
    render(project, &snapshot, notes)
}

fn assert_project_node_identities(path: &Path) {
    let project = load_project(path).unwrap();
    let html = render_project(&project, &[]);
    for module in project.modules.values() {
        for body in &module.bodies {
            for node in &body.nodes {
                let identity = format!("{}::{}::{}", module.name, body.function, node.id);
                assert_eq!(
                    html.matches(&format!("data-node=\"{identity}\"")).count(),
                    2,
                    "{identity}"
                );
            }
        }
    }
}
