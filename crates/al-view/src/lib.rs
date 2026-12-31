use al_core::{
    FunctionAddress, FunctionBody, GraphNode, Module, PortAddress, PortKind, PortOwner, Project,
    ProjectSnapshot, SnapshotEdgeKind, project_semantic_revision,
};
use al_hum::Note;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::fmt::Write;

mod presentation;
pub use presentation::{Position, PresentationLayout};

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn explanation<'a>(notes: &'a [Note], module: &str, target: &str) -> Option<&'a Note> {
    notes
        .iter()
        .find(|note| note.module == module && note.target == target && note.locale == "ru")
        .or_else(|| {
            notes
                .iter()
                .find(|note| note.module == module && note.target == target)
        })
}

struct RenderContext<'a> {
    notes: &'a [Note],
    layout: &'a PresentationLayout,
    module_revisions: BTreeMap<String, String>,
}

impl RenderContext<'_> {
    fn verification_badge(&self, note: &Note) -> String {
        match note.revision.as_deref() {
            Some(revision)
                if self
                    .module_revisions
                    .get(&note.module)
                    .is_some_and(|current| current == revision) =>
            {
                String::new()
            }
            Some(_) => " <span class=\"stale\">Stale explanation</span>".to_owned(),
            None => " <span class=\"unverified\">Unverified explanation</span>".to_owned(),
        }
    }
}

fn label(context: &RenderContext<'_>, module: &str, target: &str, fallback: &str) -> String {
    let Some(note) = explanation(context.notes, module, target) else {
        return format!(
            "{} <span class=\"generated\">Автоматическое описание</span>",
            escaped(fallback)
        );
    };
    format!(
        "{}{}",
        escaped(&note.title),
        context.verification_badge(note)
    )
}

fn rationale(context: &RenderContext<'_>, module: &str, target: &str, fallback: &str) -> String {
    explanation(context.notes, module, target)
        .map_or_else(|| escaped(fallback), |note| escaped(&note.why))
}

fn project_description_content(
    snapshot: &ProjectSnapshot,
    context: &RenderContext<'_>,
) -> (String, String) {
    let Some(entry) = snapshot.entry.as_deref() else {
        return project_description_fallback(
            "Точка входа не объявлена; ниже показаны доступные графы.",
        );
    };
    let Some((module, _)) = entry.split_once("::") else {
        return project_description_fallback(
            "Точка входа не разрешена; ниже показаны доступные графы.",
        );
    };
    let (fallback_title, fallback_description) = project_entry_fallback(snapshot, entry);
    (
        label(context, module, "module", &fallback_title),
        rationale(context, module, "module", &fallback_description),
    )
}

fn project_description_fallback(description: &str) -> (String, String) {
    ("Обзор проекта".to_owned(), description.to_owned())
}

fn project_entry_fallback(snapshot: &ProjectSnapshot, entry: &str) -> (String, String) {
    snapshot
        .functions
        .keys()
        .find(|address| function_identity(address) == entry)
        .map(|address| function_fallback(snapshot, address))
        .unwrap_or_else(|| {
            (
                "Граф приложения".to_owned(),
                "Граф точки входа не найден.".to_owned(),
            )
        })
}

fn project_description_html(
    html: &mut String,
    snapshot: &ProjectSnapshot,
    context: &RenderContext<'_>,
) {
    let (title, description) = project_description_content(snapshot, context);
    let _ = write!(
        html,
        "<section class=\"project-description\" aria-labelledby=\"project-description-heading\"><h2 id=\"project-description-heading\">Что делает приложение</h2><p><strong>{title}</strong></p><p>{description}</p></section>"
    );
}

fn module_fallback(module: &Module) -> (String, String) {
    let declarations = module.functions.len() + module.external.len();
    (
        "Раздел программы".to_owned(),
        format!(
            "Содержит {declarations} функций и {} типов.",
            module.declared_types.len()
        ),
    )
}

fn function_fallback(snapshot: &ProjectSnapshot, address: &FunctionAddress) -> (String, String) {
    let Some(function) = snapshot.functions.get(address) else {
        return (
            "Функция проекта".to_owned(),
            "Графовые шаги не найдены.".to_owned(),
        );
    };
    if function.external {
        return external_function_fallback(&function.signature);
    }
    let steps = function_step_titles(snapshot, address);
    let step_count = snapshot
        .nodes
        .keys()
        .filter(|node| node.function == *address)
        .count();
    let rationale = format!(
        "{} Графовых шагов: {step_count}.",
        signature_rationale(&function.signature)
    );
    (function_title(&steps), rationale)
}

fn function_title(steps: &[String]) -> String {
    if steps.is_empty() {
        return "Функция без графовых шагов".to_owned();
    }
    steps.join("; ")
}

fn external_function_fallback(signature: &al_core::Signature) -> (String, String) {
    (
        external_operation_title(signature),
        external_operation_description(signature),
    )
}

fn external_operation_description(signature: &al_core::Signature) -> String {
    let action = external_effects_description(signature);
    let output = external_return_description(&signature.returns);
    format!("{action}. {output}. Провайдер не привязан.")
}

fn external_operation_title(signature: &al_core::Signature) -> String {
    let titles = signature
        .effects
        .iter()
        .map(|effect| external_effect_title(effect))
        .collect::<BTreeSet<_>>();
    if titles.is_empty() {
        "Операция без объявленного доступа к ресурсам".to_owned()
    } else {
        titles.into_iter().collect::<Vec<_>>().join(" и ")
    }
}

fn external_effect_title(effect: &str) -> String {
    let Some((kind, resource)) = external_effect_parts(effect) else {
        return "Выполнить объявленный внешний эффект".to_owned();
    };
    let action = match kind {
        "read" => "Получить данные из",
        "write" => "Записать данные в",
        "observe" => "Наблюдать за",
        _ => return "Выполнить объявленный внешний эффект".to_owned(),
    };
    format!("{action} «{resource}»")
}

fn external_effect_parts(effect: &str) -> Option<(&str, &str)> {
    effect
        .split_once('(')
        .and_then(|(kind, resource)| resource.strip_suffix(')').map(|resource| (kind, resource)))
}

fn external_effects_description(signature: &al_core::Signature) -> String {
    let effects = signature
        .effects
        .iter()
        .map(|effect| external_effect_description(effect))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if effects.is_empty() {
        "Не объявляет чтение или запись ресурсов".to_owned()
    } else {
        effects.join(" и ")
    }
}

fn external_return_description(return_type: &str) -> &'static str {
    if return_type.starts_with("Result<") {
        "Результат может быть успешным или ошибочным"
    } else if return_type == "Unit" {
        "Операция не возвращает значения"
    } else {
        "Возвращённое значение передаётся вызывающему графу"
    }
}

fn external_effect_description(effect: &str) -> String {
    let Some((kind, resource)) = external_effect_parts(effect) else {
        return "Выполняет объявленный внешний эффект".to_owned();
    };
    let action = match kind {
        "read" => "Читает ресурс",
        "write" => "Записывает ресурс",
        "observe" => "Наблюдает ресурс",
        _ => return "Выполняет объявленный внешний эффект".to_owned(),
    };
    format!("{action} «{resource}»")
}

fn node_fallback_for_project(
    project: &Project,
    module: &Module,
    node: &GraphNode,
) -> (String, String) {
    let Some(target) = resolve_function_target(project, &module.name, &node.callee) else {
        return node_fallback(node);
    };
    let Some(signature) = external_signature(project, &target) else {
        return node_fallback(node);
    };
    (
        external_operation_title(signature),
        external_operation_description(signature),
    )
}

fn function_step_titles(snapshot: &ProjectSnapshot, address: &FunctionAddress) -> Vec<String> {
    snapshot
        .nodes
        .values()
        .filter(|node| node.address.function == *address)
        .map(|node| node_operation_title(&node.callee))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn signature_rationale(signature: &al_core::Signature) -> String {
    format!(
        "Количество параметров: {}; возвращает значение; объявлено эффектов: {}.",
        signature.args.len(),
        signature.effects.len()
    )
}

fn node_visual_kind(
    project: &Project,
    module: &Module,
    node: &GraphNode,
) -> (&'static str, &'static str) {
    if let Some(kind) = core_node_visual_kind(&node.callee) {
        return kind;
    }
    let Some(target) = resolve_function_target(project, &module.name, &node.callee) else {
        return ("operation", "Операция");
    };
    if external_signature(project, &target).is_some() {
        ("external-operation", "Внешняя операция")
    } else {
        ("function-call", "Вызов функции")
    }
}

fn core_node_visual_kind(callee: &str) -> Option<(&'static str, &'static str)> {
    match callee {
        "core::gt" | "core::eq" => Some(("decision", "Условие")),
        "core::case_result" | "core::choose" => Some(("branch", "Ветвление")),
        "core::ok" | "core::err" => Some(("result", "Результат")),
        "core::filter" | "core::map" | "core::fold" => Some(("collection", "Коллекция")),
        _ => None,
    }
}

fn external_signature<'a>(
    project: &'a Project,
    target: &FunctionAddress,
) -> Option<&'a al_core::Signature> {
    project
        .modules
        .get(&target.module_path)?
        .external
        .iter()
        .find(|signature| signature.name == target.function)
}

fn node_fallback(node: &GraphNode) -> (String, String) {
    (
        node_operation_title(&node.callee),
        node_fallback_rationale(node),
    )
}

fn node_operation_title(callee: &str) -> String {
    match callee {
        "core::case_result" => "Обработать результат вызова".to_owned(),
        "core::err" => "Сформировать ошибочный результат".to_owned(),
        "core::ok" => "Сформировать успешный результат".to_owned(),
        "core::filter" => "Отфильтровать элементы списка".to_owned(),
        "core::map" => "Преобразовать элементы списка".to_owned(),
        "core::fold" => "Свернуть список в одно значение".to_owned(),
        "core::len" => "Получить длину списка".to_owned(),
        "core::gt" => "Сравнить значения: больше ли первое".to_owned(),
        "core::eq" => "Проверить равенство значений".to_owned(),
        operation if operation.starts_with("core::") => "Выполнить операцию".to_owned(),
        _ => "Передать управление связанной функции".to_owned(),
    }
}

fn node_fallback_rationale(node: &GraphNode) -> String {
    format!(
        "Число входных значений: {}; дополнительных обработчиков: {}.",
        node.arguments.len(),
        node.callbacks.len()
    )
}

fn overview_function_fallback(
    snapshot: &ProjectSnapshot,
    function: &FunctionAddress,
) -> (String, String) {
    function_fallback(snapshot, function)
}

fn ordered_nodes(body: &FunctionBody) -> Vec<&GraphNode> {
    let mut ordered = Vec::new();
    let mut visited = HashSet::new();
    while ordered.len() < body.nodes.len() {
        let next = body
            .nodes
            .iter()
            .find(|node| {
                !visited.contains(node.id.as_str())
                    && node
                        .after
                        .iter()
                        .all(|dependency| visited.contains(dependency.as_str()))
                    && node
                        .arguments
                        .iter()
                        .filter_map(|reference| reference.strip_prefix('@'))
                        .all(|reference| {
                            visited.contains(reference.split('.').next().unwrap_or_default())
                        })
            })
            .expect("the semantic checker rejected all node dependency cycles");
        visited.insert(next.id.as_str());
        ordered.push(next);
    }
    ordered
}

fn layout_attributes(
    layout: &PresentationLayout,
    projection: &str,
    address: &str,
    index: usize,
) -> String {
    layout_attributes_at(
        layout,
        projection,
        address,
        layout.position_or_default(projection, address, index),
    )
}

fn layout_attributes_at(
    layout: &PresentationLayout,
    projection: &str,
    address: &str,
    default: Position,
) -> String {
    let position = layout
        .position(projection, address)
        .copied()
        .unwrap_or(default);
    format!(
        " data-layout-projection=\"{projection}\" data-layout-address=\"{}\" data-layout-x=\"{}\" data-layout-y=\"{}\" style=\"--node-x:{}px;--node-y:{}px\"",
        escaped(address),
        position.x,
        position.y,
        position.x,
        position.y
    )
}

fn node_html(
    html: &mut String,
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    context: &RenderContext<'_>,
    index_offset: usize,
) {
    for (index, node) in ordered_nodes(body).into_iter().enumerate() {
        let target = format!("{}/@{}", body.function, node.id);
        let (fallback_label, fallback_why) = node_fallback_for_project(project, module, node);
        let node_label = label(context, &module.name, &target, &fallback_label);
        let node_why = rationale(context, &module.name, &target, &fallback_why);
        let address = format!("{}::{}::{}", module.name, body.function, node.id);
        let placement = layout_attributes(context.layout, "flow", &address, index + index_offset);
        let drill_target = resolve_function_target(project, &module.name, &node.callee)
            .map(|target| {
                format!(
                    " data-drill-target=\"{}\"",
                    escaped(&function_dom_id(&target.module_path, &target.function))
                )
            })
            .unwrap_or_default();
        let source = module
            .source_text
            .get(node.source_span.byte_start..node.source_span.byte_end)
            .expect("parsed node spans must reference the retained module source");
        let source = escaped(source);
        let (kind, badge) = node_visual_kind(project, module, node);
        let _ = write!(
            html,
            "<li class=\"node graph-node node-{kind}\" data-node-kind=\"{kind}\" id=\"{}\" data-node=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph block\" title=\"Drag or use arrow keys to move\">↕</button><span class=\"node-kind\">{badge}</span><button class=\"node-select\" type=\"button\" data-select-node=\"{}\" data-selection-rationale=\"{}\" data-selection-source=\"{}\"{} aria-controls=\"graph-inspector\">{node_label}</button>\
            <small class=\"prose\">{node_why}</small><code class=\"technical\">@{}: {} = {}({})</code></li>",
            escaped(&node_dom_id(&module.name, &body.function, &node.id)),
            escaped(&address),
            escaped(&address),
            escaped(&node_why),
            source,
            drill_target,
            escaped(&node.id),
            escaped(&node.result_type),
            call_target_html(
                project,
                &module.name,
                &body.function,
                &node.id,
                &node.callee
            ),
            escaped(&node.argument_values.join(", "))
        );
    }
}

pub fn port_identity(address: &PortAddress) -> String {
    let owner = match &address.owner {
        PortOwner::Function(function) => {
            format!("{}::{}", function.module_path, function.function)
        }
        PortOwner::Node(node) => format!(
            "{}::{}::@{}",
            node.function.module_path, node.function.function, node.node_id
        ),
    };
    let kind = match &address.kind {
        PortKind::Parameter(index) => format!("parameter:{index}"),
        PortKind::Input(index) => format!("input:{index}"),
        PortKind::Output => "output".to_owned(),
        PortKind::Return => "return".to_owned(),
    };
    format!("{owner}::{kind}")
}

fn port_dom_id(identity: &str) -> String {
    format!(
        "port-{}",
        identity
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn port_function(owner: &PortOwner) -> &FunctionAddress {
    match owner {
        PortOwner::Function(function) => function,
        PortOwner::Node(node) => &node.function,
    }
}

fn function_ports_html(html: &mut String, snapshot: &ProjectSnapshot, function: &FunctionAddress) {
    html.push_str("<ul class=\"ports data technical\" aria-label=\"Typed ports\">");
    for port in snapshot
        .ports
        .values()
        .filter(|port| port_function(&port.address.owner) == function)
    {
        let identity = port_identity(&port.address);
        let dom_id = port_dom_id(&identity);
        let type_name = port.type_name.as_deref().unwrap_or("unknown");
        let _ = write!(
            html,
            "<li class=\"port\" id=\"{}\" data-port=\"{}\" data-port-type=\"{}\"><button class=\"port-select\" type=\"button\" data-select-port=\"{}\" aria-controls=\"graph-inspector\" aria-pressed=\"false\">{}: {}</button></li>",
            escaped(&dom_id),
            escaped(&identity),
            escaped(type_name),
            escaped(&identity),
            escaped(&identity),
            escaped(type_name)
        );
    }
    html.push_str("</ul>");
}

fn edge_kind_name(kind: SnapshotEdgeKind) -> &'static str {
    match kind {
        SnapshotEdgeKind::Data => "data",
        SnapshotEdgeKind::Completion => "completion",
        SnapshotEdgeKind::ReturnBarrier => "return-barrier",
        SnapshotEdgeKind::Invocation => "invocation",
        SnapshotEdgeKind::Callback => "callback",
    }
}

fn domain_name(domain: al_core::ExecutionDomain) -> &'static str {
    match domain {
        al_core::ExecutionDomain::Compute => "compute",
        al_core::ExecutionDomain::Relational => "relational",
    }
}

fn transfer_kind_name(kind: al_core::TransferKind) -> &'static str {
    match kind {
        al_core::TransferKind::MaterializedRows => "materialized-rows",
        al_core::TransferKind::ScalarResult => "scalar-result",
    }
}

fn function_identity(function: &FunctionAddress) -> String {
    format!("{}::{}", function.module_path, function.function)
}

fn function_dom_id(module_path: &str, function: &str) -> String {
    let mut id = String::from("function");
    for component in [module_path, function] {
        id.push('-');
        for byte in component.bytes() {
            let _ = write!(id, "{byte:02x}");
        }
    }
    id
}

fn module_dom_id(module_path: &str) -> String {
    let mut id = String::from("module-");
    for byte in module_path.bytes() {
        let _ = write!(id, "{byte:02x}");
    }
    id
}

fn node_dom_id(module_path: &str, function: &str, node_id: &str) -> String {
    format!(
        "node-{}-{}-{}",
        module_path
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        function
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        node_id
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn data_node_dom_id(module_path: &str, function: &str, node_id: &str) -> String {
    format!(
        "node-data-{}-{}-{}",
        module_path
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        function
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        node_id
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn callback_target_dom_id(target: &str) -> Option<String> {
    let (module_path, function) = target.rsplit_once("::")?;
    Some(function_dom_id(module_path, function))
}

fn resolve_function_target(
    project: &Project,
    current_module: &str,
    callee: &str,
) -> Option<FunctionAddress> {
    let (module_path, function) = match callee.rsplit_once("::") {
        Some(("core", _)) => return None,
        Some((module_path, function)) => (module_path, function),
        None => (current_module, callee),
    };
    let module = project.modules.get(module_path)?;
    module
        .functions
        .iter()
        .chain(&module.external)
        .any(|signature| signature.name == function)
        .then(|| FunctionAddress {
            module_path: module_path.to_owned(),
            function: function.to_owned(),
        })
}

fn call_target_html(
    project: &Project,
    current_module: &str,
    current_function: &str,
    node_id: &str,
    callee: &str,
) -> String {
    let Some(target) = resolve_function_target(project, current_module, callee) else {
        return escaped(callee);
    };
    let identity = function_identity(&target);
    let anchor = function_dom_id(&target.module_path, &target.function);
    let call_site_id = node_dom_id(current_module, current_function, node_id);
    format!(
        "<a class=\"call-link\" data-call-link=\"{}\" data-call-site-id=\"{}\" data-call-site-data-id=\"{}\" href=\"#{}\">{}</a>",
        escaped(&identity),
        escaped(&call_site_id),
        escaped(&data_node_dom_id(current_module, current_function, node_id)),
        escaped(&anchor),
        escaped(callee)
    )
}

fn node_identity(node: &al_core::NodeAddress) -> String {
    format!("{}::{}", function_identity(&node.function), node.node_id)
}

fn edges_html(html: &mut String, snapshot: &ProjectSnapshot, function: &FunctionAddress) {
    html.push_str("<ul class=\"edges technical\" aria-label=\"Graph edges\">");
    for edge in snapshot
        .edges
        .iter()
        .filter(|edge| &edge.function == function)
    {
        edge_html(html, function, edge);
    }
    html.push_str("</ul>");
}

fn edge_html(html: &mut String, function: &FunctionAddress, edge: &al_core::SnapshotEdge) {
    let function_id = function_identity(function);
    let kind = edge_kind_name(edge.kind);
    let _ = write!(
        html,
        "<li class=\"edge\" data-edge-kind=\"{kind}\" data-function=\"{}\" data-from=\"{}\" data-to=\"{}\">{kind}: {} → {}</li>",
        escaped(&function_id),
        escaped(&edge.from),
        escaped(&edge.to),
        escaped(&edge.from),
        escaped(&edge.to)
    );
}

fn graph_edge_endpoint(function: &FunctionAddress, endpoint: &str) -> String {
    let local_node = match endpoint {
        "return" => "@return",
        node if node.starts_with('@') => node
            .strip_prefix('@')
            .unwrap_or(node)
            .split(".input[")
            .next()
            .unwrap_or_default(),
        _ => "@inputs",
    };
    format!(
        "{}::{}::{local_node}",
        function.module_path, function.function
    )
}

fn edge_is_visible_in_projection(kind: SnapshotEdgeKind, projection: &str) -> bool {
    match projection {
        "flow" => matches!(
            kind,
            SnapshotEdgeKind::Data | SnapshotEdgeKind::Completion | SnapshotEdgeKind::ReturnBarrier
        ),
        "data" => kind == SnapshotEdgeKind::Data,
        _ => false,
    }
}

fn graph_edges_html(
    html: &mut String,
    snapshot: &ProjectSnapshot,
    function: &FunctionAddress,
    projection: &str,
) {
    let marker = format!(
        "graph-arrow-{}-{projection}",
        function_dom_id(&function.module_path, &function.function)
    );
    let _ = write!(
        html,
        "<svg class=\"graph-links\" data-graph-projection=\"{projection}\" role=\"img\" aria-label=\"Graph connections\"><defs><marker id=\"{marker}\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto-start-reverse\"><path d=\"M 0 0 L 10 5 L 0 10 z\"></path></marker></defs>"
    );
    for edge in snapshot.edges.iter().filter(|edge| {
        &edge.function == function && edge_is_visible_in_projection(edge.kind, projection)
    }) {
        graph_edge_html(html, edge, function, &marker);
    }
    html.push_str("</svg>");
}

fn graph_edge_html(
    html: &mut String,
    edge: &al_core::SnapshotEdge,
    function: &FunctionAddress,
    marker: &str,
) {
    let from = graph_edge_endpoint(function, &edge.from);
    let to = graph_edge_endpoint(function, &edge.to);
    let kind = edge_kind_name(edge.kind);
    let _ = write!(
        html,
        "<path class=\"graph-edge graph-edge-{kind}\" data-edge-kind=\"{kind}\" data-from=\"{}\" data-to=\"{}\" marker-end=\"url(#{marker})\"><title>{}: {} → {}</title></path>",
        escaped(&from),
        escaped(&to),
        kind,
        escaped(&edge.from),
        escaped(&edge.to)
    );
}

fn diagram_mode_controls_html(html: &mut String) {
    html.push_str("<div class=\"diagram-mode-controls\" role=\"group\" aria-label=\"Детализация этой блок-схемы\">");
    for (mode, title) in [
        ("prose", "Только пояснения"),
        ("details", "Пояснения, код и детали"),
    ] {
        let pressed = mode == "prose";
        let _ = write!(
            html,
            "<button type=\"button\" data-set-mode=\"{mode}\" aria-pressed=\"{pressed}\">{title}</button>"
        );
    }
    html.push_str("</div>");
}

fn input_node_html(
    html: &mut String,
    module: &Module,
    function: &str,
    signature: &al_core::Signature,
    layout: &PresentationLayout,
    projection: &str,
) {
    if signature.args.is_empty() {
        return;
    }
    let address = format!("{}::{function}::@inputs", module.name);
    let placement = layout_attributes(layout, projection, &address, 0);
    let inputs = signature
        .args
        .iter()
        .zip(&signature.arg_types)
        .map(|(name, type_name)| format!("{name}: {type_name}"))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = write!(
        html,
        "<li class=\"graph-node graph-inputs node-input\" data-node-kind=\"input\" data-node=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph input\" title=\"Drag or use arrow keys to move\">↕</button><span class=\"node-kind\">Входные данные</span><strong>Входные данные</strong><small>{}</small></li>",
        escaped(&address),
        escaped(&inputs)
    );
}

fn execution_region_description(region: &al_core::ExecutionRegion) -> String {
    let domain = domain_name(region.domain);
    let constraints = region
        .domain_constraints
        .iter()
        .map(|domain| domain_name(*domain))
        .collect::<Vec<_>>()
        .join(", ");
    let effects = region
        .transitive_effects
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    format!("Execution domain: {domain}; constraints: {constraints}; effects: {effects}")
}

fn execution_region_html(html: &mut String, region: &al_core::ExecutionRegion) {
    let function = &region.address.function;
    let domain = domain_name(region.domain);
    let _ = write!(
        html,
        "<p class=\"domain technical\" data-function=\"{}\" data-domain=\"{domain}\">{}</p>",
        escaped(&function_identity(function)),
        escaped(&execution_region_description(region))
    );
}

fn transfer_point_html(html: &mut String, transfer: &al_core::TransferPoint) {
    let source = node_identity(&transfer.source);
    let from = function_identity(&transfer.from.function);
    let to = function_identity(&transfer.to.function);
    let kind = transfer_kind_name(transfer.kind);
    let _ = write!(
        html,
        "<p class=\"transfer technical\" data-transfer-kind=\"{kind}\" data-source=\"{}\" data-from=\"{}\" data-to=\"{}\" data-transfer-type=\"{}\">{kind}: {} → {} ({})</p>",
        escaped(&source),
        escaped(&from),
        escaped(&to),
        escaped(&transfer.value_type),
        escaped(&from),
        escaped(&to),
        escaped(&transfer.value_type)
    );
}

fn execution_details_html(
    html: &mut String,
    snapshot: &ProjectSnapshot,
    function: &FunctionAddress,
) {
    let region_address = al_core::RegionAddress {
        function: function.clone(),
    };
    if let Some(region) = snapshot.execution.regions.get(&region_address) {
        execution_region_html(html, region);
    }
    for transfer in snapshot
        .execution
        .transfer_points
        .iter()
        .filter(|point| point.source.function == *function)
    {
        transfer_point_html(html, transfer);
    }
}

fn callback_slots_html(html: &mut String, snapshot: &ProjectSnapshot, function: &FunctionAddress) {
    for slot in snapshot
        .callback_slots
        .iter()
        .filter(|slot| &slot.call_site.function == function)
    {
        callback_slot_html(html, slot);
    }
}

fn callback_slot_html(html: &mut String, slot: &al_core::CallbackSlot) {
    let call_site = format!(
        "{}::{}::{}",
        slot.call_site.function.module_path,
        slot.call_site.function.function,
        slot.call_site.node_id
    );
    let target_anchor = callback_target_dom_id(&slot.target)
        .expect("resolved callback targets must use a qualified function path");
    let call_site_anchor = node_dom_id(
        &slot.call_site.function.module_path,
        &slot.call_site.function.function,
        &slot.call_site.node_id,
    );
    let _ = write!(
        html,
        "<a class=\"technical callback-slot\" data-edge-kind=\"callback\" data-call-site=\"{}\" data-call-site-id=\"{}\" data-call-site-data-id=\"{}\" data-callback-index=\"{}\" data-callback-target=\"{}\" data-callback-link=\"{}\" href=\"#{}\">callback slot {}: {} ({}) → {}</a>",
        escaped(&call_site),
        escaped(&call_site_anchor),
        escaped(&data_node_dom_id(
            &slot.call_site.function.module_path,
            &slot.call_site.function.function,
            &slot.call_site.node_id,
        )),
        slot.index,
        escaped(&slot.target),
        escaped(&slot.target),
        escaped(&target_anchor),
        slot.index,
        escaped(&slot.target),
        escaped(&slot.parameter_types.join(", ")),
        escaped(&slot.return_type)
    );
}

fn return_barrier_html(
    html: &mut String,
    snapshot: &ProjectSnapshot,
    function: &FunctionAddress,
    layout: &PresentationLayout,
    index: usize,
    projection: &str,
) {
    let Some(selector) = snapshot.return_selectors.get(function) else {
        return;
    };
    let address = format!("{}::{}", function.module_path, function.function);
    let layout_address = format!("{address}::@return");
    let placement = layout_attributes(layout, projection, &layout_address, index);
    let _ = write!(
        html,
        "<li class=\"return-barrier graph-node node-return\" data-node-kind=\"return\" data-edge-kind=\"return-barrier\" data-function=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph block\" title=\"Drag or use arrow keys to move\">↕</button><span class=\"node-kind\">Возврат</span><span class=\"prose\">Function return</span><code class=\"technical\">return {}</code></li>",
        escaped(&address),
        escaped(&selector.expression)
    );
}

fn declaration_source_html(html: &mut String, module: &Module, signature: &al_core::Signature) {
    let source = module
        .source_text
        .get(signature.source_span.byte_start..signature.source_span.byte_end)
        .expect("parsed declaration spans must reference the retained module source");
    let _ = write!(
        html,
        "<pre class=\"technical source\"><code>{}</code></pre>",
        escaped(source)
    );
}

fn project_call_edges(snapshot: &ProjectSnapshot) -> BTreeSet<(FunctionAddress, FunctionAddress)> {
    snapshot
        .execution
        .call_sites
        .iter()
        .filter_map(|site| {
            let target = site
                .target_region
                .as_ref()
                .map(|region| region.function.clone())
                .or_else(|| snapshot_symbol_target(snapshot, &site.callee))?;
            snapshot
                .functions
                .contains_key(&site.call_site.function)
                .then_some((site.call_site.function.clone(), target))
        })
        .filter(|(_, target)| snapshot.functions.contains_key(target))
        .collect()
}

fn returning_call_edges(
    snapshot: &ProjectSnapshot,
    edges: &BTreeSet<(FunctionAddress, FunctionAddress)>,
) -> BTreeSet<(FunctionAddress, FunctionAddress)> {
    edges
        .iter()
        .filter(|(_, target)| {
            snapshot
                .functions
                .get(target)
                .is_some_and(|function| function.signature.returns != "Unit")
        })
        .cloned()
        .collect()
}

fn snapshot_symbol_target(snapshot: &ProjectSnapshot, callee: &str) -> Option<FunctionAddress> {
    match snapshot.symbol_index.get(callee)? {
        al_core::DeclarationAddress::Function(address)
        | al_core::DeclarationAddress::External(address) => Some(address.clone()),
        al_core::DeclarationAddress::Type(_) => None,
    }
}

fn call_adjacency(
    edges: &BTreeSet<(FunctionAddress, FunctionAddress)>,
) -> BTreeMap<FunctionAddress, Vec<FunctionAddress>> {
    let mut outgoing = BTreeMap::<FunctionAddress, Vec<FunctionAddress>>::new();
    for (source, target) in edges {
        outgoing
            .entry(source.clone())
            .or_default()
            .push(target.clone());
    }
    outgoing
}

fn project_entry(snapshot: &ProjectSnapshot) -> Option<FunctionAddress> {
    let entry = snapshot.entry.as_deref()?;
    snapshot
        .functions
        .keys()
        .find(|address| function_identity(address) == entry)
        .cloned()
}

fn reachable_function_depths(
    entry: Option<FunctionAddress>,
    outgoing: &BTreeMap<FunctionAddress, Vec<FunctionAddress>>,
) -> BTreeMap<FunctionAddress, usize> {
    let mut depths = BTreeMap::new();
    let mut pending = VecDeque::new();
    if let Some(entry) = entry {
        depths.insert(entry.clone(), 0);
        pending.push_back(entry);
    }
    while let Some(source) = pending.pop_front() {
        let next_depth = depths[&source] + 1;
        for target in outgoing.get(&source).into_iter().flatten() {
            if !depths.contains_key(target) {
                depths.insert(target.clone(), next_depth);
                pending.push_back(target.clone());
            }
        }
    }
    depths
}

fn overview_function_order(
    snapshot: &ProjectSnapshot,
    edges: &BTreeSet<(FunctionAddress, FunctionAddress)>,
) -> Vec<(FunctionAddress, usize)> {
    let outgoing = call_adjacency(edges);
    let mut depths = reachable_function_depths(project_entry(snapshot), &outgoing);
    add_unreachable_functions(snapshot, &mut depths);
    let mut ordered = depths.into_iter().collect::<Vec<_>>();
    ordered.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));
    ordered
}

fn add_unreachable_functions(
    snapshot: &ProjectSnapshot,
    depths: &mut BTreeMap<FunctionAddress, usize>,
) {
    let next_depth = depths.values().copied().max().unwrap_or(0) + 1;
    for address in snapshot.functions.keys() {
        depths.entry(address.clone()).or_insert(next_depth);
    }
}

fn project_overview_html(
    html: &mut String,
    snapshot: &ProjectSnapshot,
    context: &RenderContext<'_>,
) {
    let edges = project_call_edges(snapshot);
    let returns_value = returning_call_edges(snapshot, &edges);
    let order = overview_function_order(snapshot, &edges);
    project_overview_header(html);
    project_overview_edges_html(html, &edges, &returns_value);
    project_overview_nodes_html(html, snapshot, context, &order);
    html.push_str("</ol></div></section>");
}

fn project_overview_header(html: &mut String) {
    html.push_str("<section class=\"project-overview\" data-graph-mode=\"prose\" aria-labelledby=\"project-overview-heading\"><h2 id=\"project-overview-heading\">Проектная карта вызовов</h2><p>Нажмите функцию, чтобы открыть её блок-схему. Внутри схемы можно переходить к вызываемым функциям и обработчикам.</p>");
    diagram_mode_controls_html(html);
    html.push_str("<div class=\"graph-viewport\" data-layout-stage=\"overview\" role=\"region\" aria-label=\"Глобальная карта вызовов проекта\"><ol class=\"project-overview-graph\">");
}

fn project_overview_edges_html(
    html: &mut String,
    edges: &BTreeSet<(FunctionAddress, FunctionAddress)>,
    returning: &BTreeSet<(FunctionAddress, FunctionAddress)>,
) {
    html.push_str("<svg class=\"graph-links\" role=\"img\" aria-label=\"Связи вызовов функций\"><defs><marker id=\"graph-arrow-overview-call\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M 0 0 L 10 5 L 0 10 z\"></path></marker><marker id=\"graph-arrow-overview-call-start\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto-start-reverse\"><path d=\"M 0 0 L 10 5 L 0 10 z\"></path></marker></defs>");
    for (source, target) in edges {
        let returns_value = returning.contains(&(source.clone(), target.clone()));
        project_overview_edge_html(html, source, target, returns_value);
    }
    html.push_str("</svg>");
}

fn project_overview_edge_html(
    html: &mut String,
    source: &FunctionAddress,
    target: &FunctionAddress,
    returns_value: bool,
) {
    let from = function_identity(source);
    let to = function_identity(target);
    let marker_start = if returns_value {
        " marker-start=\"url(#graph-arrow-overview-call-start)\""
    } else {
        ""
    };
    let return_label = if returns_value {
        "; значение возвращается"
    } else {
        ""
    };
    let _ = write!(
        html,
        "<path class=\"graph-edge graph-edge-call\" data-edge-kind=\"call\" data-from=\"{}\" data-to=\"{}\" data-returns-value=\"{}\"{marker_start} marker-end=\"url(#graph-arrow-overview-call)\"><title>{} → {}{return_label}</title></path>",
        escaped(&from),
        escaped(&to),
        returns_value,
        escaped(&from),
        escaped(&to)
    );
}

fn project_overview_nodes_html(
    html: &mut String,
    snapshot: &ProjectSnapshot,
    context: &RenderContext<'_>,
    order: &[(FunctionAddress, usize)],
) {
    let mut columns = BTreeMap::<usize, usize>::new();
    for (address, depth) in order {
        let position = overview_position(&mut columns, *depth);
        let view = overview_node_view(snapshot, context, address, position);
        project_overview_node_html(html, view);
    }
}

fn overview_position(columns: &mut BTreeMap<usize, usize>, depth: usize) -> Position {
    let column = columns.entry(depth).or_default();
    let position = Position {
        x: 40.0 + *column as f64 * 300.0,
        y: 40.0 + depth as f64 * 190.0,
    };
    *column += 1;
    position
}

struct OverviewNodeView {
    identity: String,
    title: String,
    rationale: String,
    placement: String,
    target: String,
    dom_id: String,
    entry_class: &'static str,
    kind: &'static str,
    badge: &'static str,
}

fn overview_node_view(
    snapshot: &ProjectSnapshot,
    context: &RenderContext<'_>,
    address: &FunctionAddress,
    default_position: Position,
) -> OverviewNodeView {
    let identity = function_identity(address);
    let (fallback_title, fallback_rationale) = overview_function_fallback(snapshot, address);
    let (kind, badge) = overview_node_kind(snapshot, address);
    OverviewNodeView {
        title: label(
            context,
            &address.module_path,
            &address.function,
            &fallback_title,
        ),
        rationale: rationale(
            context,
            &address.module_path,
            &address.function,
            &fallback_rationale,
        ),
        placement: layout_attributes_at(context.layout, "overview", &identity, default_position),
        target: function_dom_id(&address.module_path, &address.function),
        dom_id: function_dom_id(&address.module_path, &address.function),
        entry_class: if snapshot.entry.as_deref() == Some(&identity) {
            " project-entry"
        } else {
            ""
        },
        kind,
        badge,
        identity,
    }
}

fn overview_node_kind(
    snapshot: &ProjectSnapshot,
    address: &FunctionAddress,
) -> (&'static str, &'static str) {
    let is_external = snapshot
        .functions
        .get(address)
        .is_some_and(|function| function.external);
    if is_external {
        ("external-operation", "Внешняя операция")
    } else {
        ("function", "Функция")
    }
}

fn project_overview_node_html(html: &mut String, view: OverviewNodeView) {
    let _ = write!(
        html,
        "<li class=\"graph-node project-function node-{}{}\" data-node-kind=\"{}\" id=\"overview-node-{}\" data-node=\"{}\"{}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Переместить функцию на карте\" title=\"Перетащите или используйте стрелки\">↕</button><span class=\"node-kind\">{}</span><button class=\"node-select\" type=\"button\" data-select-node=\"{}\" data-selection-rationale=\"{}\" data-drill-target=\"{}\" data-drill-on-click=\"true\" aria-controls=\"graph-inspector\">{}</button><small class=\"prose\">{}</small><code class=\"technical\">{}</code></li>",
        view.kind,
        view.entry_class,
        view.kind,
        escaped(&view.dom_id),
        escaped(&view.identity),
        view.placement,
        view.badge,
        escaped(&view.identity),
        view.rationale,
        escaped(&view.target),
        view.title,
        view.rationale,
        escaped(&view.identity)
    );
}

fn function_html(
    html: &mut String,
    project: &Project,
    module: &Module,
    snapshot: &ProjectSnapshot,
    context: &RenderContext<'_>,
) {
    for signature in module.functions.iter().chain(&module.external) {
        let name = &signature.name;
        let is_external = module
            .external
            .iter()
            .any(|external| external.name == *name);
        let address = FunctionAddress {
            module_path: module.name.clone(),
            function: name.clone(),
        };
        let (fallback_title, fallback_rationale) = if is_external {
            external_function_fallback(signature)
        } else {
            function_fallback(snapshot, &address)
        };
        let _ = write!(
            html,
            "<details class=\"function\" data-scope-anchor=\"{}\"><summary><span class=\"prose\">{}</span><small class=\"prose\">{}</small>\
            <code class=\"technical\">{}::{}</code></summary>\
            <p class=\"technical\">({:?}) → {} effects={:?}</p>",
            escaped(&function_dom_id(&module.name, name)),
            label(context, &module.name, name, &fallback_title),
            rationale(context, &module.name, name, &fallback_rationale),
            escaped(&module.name),
            escaped(name),
            escaped(&signature.arg_types.join(", ")),
            escaped(&signature.returns),
            escaped(&signature.effects.join(", "))
        );
        html.push_str(&format!(
            "<span class=\"function-anchor\" id=\"{}\"></span>",
            escaped(&function_dom_id(&module.name, name))
        ));
        declaration_source_html(html, module, signature);
        if is_external {
            let description = escaped(&external_operation_description(signature));
            let _ = write!(
                html,
                "<p class=\"external-contract prose\">{description}</p><p class=\"external-contract prose provider-status\">Реализация этой операции находится вне проекта; подключённый поставщик не указан.</p>"
            );
        }
        if let Some(body) = module.bodies.iter().find(|body| body.function == *name) {
            html.push_str("<div class=\"graph-diagram\" data-graph-mode=\"prose\" data-diagram-projection=\"flow\">");
            diagram_mode_controls_html(html);
            html.push_str("<div class=\"graph-viewport\" data-layout-stage=\"flow\" role=\"region\" aria-label=\"Execution flow graph\"><ol class=\"flow\">");
            graph_edges_html(html, snapshot, &address, "flow");
            input_node_html(html, module, name, signature, context.layout, "flow");
            let index_offset = usize::from(!signature.args.is_empty());
            node_html(html, project, module, body, context, index_offset);
            return_barrier_html(
                html,
                snapshot,
                &address,
                context.layout,
                body.nodes.len() + index_offset,
                "flow",
            );
            html.push_str("</ol></div>");
            edges_html(html, snapshot, &address);
            execution_details_html(html, snapshot, &address);
            callback_slots_html(html, snapshot, &address);
            html.push_str("</div><div class=\"data\"><div class=\"graph-diagram\" data-graph-mode=\"prose\" data-diagram-projection=\"data\">");
            diagram_mode_controls_html(html);
            html.push_str("<p>Потоки данных и зависимости</p><div class=\"graph-viewport\" data-layout-stage=\"data\" role=\"region\" aria-label=\"Dataflow graph\"><ol class=\"data-stage\">");
            graph_edges_html(html, snapshot, &address, "data");
            input_node_html(html, module, name, signature, context.layout, "data");
            for (index, node) in ordered_nodes(body).into_iter().enumerate() {
                let node_address = format!("{}::{name}::{}", module.name, node.id);
                let placement =
                    layout_attributes(context.layout, "data", &node_address, index + index_offset);
                let (fallback_title, fallback_rationale) =
                    node_fallback_for_project(project, module, node);
                let node_label = label(
                    context,
                    &module.name,
                    &format!("{name}/@{}", node.id),
                    &fallback_title,
                );
                let node_why = rationale(
                    context,
                    &module.name,
                    &format!("{name}/@{}", node.id),
                    &fallback_rationale,
                );
                let drill_target = resolve_function_target(project, &module.name, &node.callee)
                    .map(|target| {
                        format!(
                            " data-drill-target=\"{}\"",
                            escaped(&function_dom_id(&target.module_path, &target.function))
                        )
                    })
                    .unwrap_or_default();
                let source = module
                    .source_text
                    .get(node.source_span.byte_start..node.source_span.byte_end)
                    .expect("parsed node spans must reference the retained module source");
                let source = escaped(source);
                let (kind, badge) = node_visual_kind(project, module, node);
                let _ = write!(
                    html,
                    "<li class=\"graph-node node-{kind}\" data-node-kind=\"{kind}\" id=\"{}\" data-node=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph block\" title=\"Drag or use arrow keys to move\">↕</button><span class=\"node-kind\">{badge}</span><button class=\"node-select\" type=\"button\" data-select-node=\"{}\" data-selection-rationale=\"{}\" data-selection-source=\"{}\"{} aria-controls=\"graph-inspector\">{}</button><span class=\"technical\"> — inputs: {}; after: {}</span></li>",
                    escaped(&data_node_dom_id(&module.name, name, &node.id)),
                    escaped(&node_address),
                    escaped(&node_address),
                    escaped(&node_why),
                    source,
                    drill_target,
                    node_label,
                    escaped(&node.arguments.join(", ")),
                    escaped(&node.after.join(", "))
                );
            }
            return_barrier_html(
                html,
                snapshot,
                &address,
                context.layout,
                body.nodes.len() + index_offset,
                "data",
            );
            html.push_str("</ol></div>");
            function_ports_html(html, snapshot, &address);
            html.push_str("</div></div>");
        } else {
            html.push_str("<div class=\"data\"><div class=\"graph-diagram\" data-graph-mode=\"prose\" data-diagram-projection=\"data\">");
            diagram_mode_controls_html(html);
            function_ports_html(html, snapshot, &address);
            html.push_str("</div></div>");
        }
        html.push_str("</details>");
    }
}

pub fn render(project: &Project, snapshot: &ProjectSnapshot, notes: &[Note]) -> String {
    render_with_layout(project, snapshot, notes, &PresentationLayout::default())
}

pub fn render_with_layout(
    project: &Project,
    snapshot: &ProjectSnapshot,
    notes: &[Note],
    layout: &PresentationLayout,
) -> String {
    let context = RenderContext {
        notes,
        layout,
        module_revisions: project
            .modules
            .keys()
            .filter_map(|name| {
                project_semantic_revision(project, name).map(|revision| (name.clone(), revision))
            })
            .collect(),
    };
    let mut html = String::from(
        r#"<!doctype html><html lang="ru"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><title>Схема AgentLang</title>
<style>
:root{color-scheme:dark;font:16px/1.5 system-ui,sans-serif;background:#101722;color:#e9edf5}
body{max-width:1080px;margin:auto;padding:2rem}h1{margin:0 0 .3rem}header p{color:#aeb8c8}
nav{display:flex;gap:.6rem;flex-wrap:wrap;margin:1.5rem 0}button{background:#273449;color:inherit;border:1px solid #62748e;border-radius:.5rem;padding:.55rem .9rem;cursor:pointer}
button[aria-pressed=true]{border-color:#8fdcd7;background:#22545c}button.outline-target{display:block;width:100%;text-align:left;font:inherit}button.outline-target:focus-visible{outline:2px solid #8fdcd7;outline-offset:2px}button.node-select{display:block;text-align:left;font:inherit;background:transparent;border:0;padding:0;color:inherit}button.node-select:focus-visible,button.node-move:focus-visible{outline:2px solid #8fdcd7;outline-offset:3px}button.node-move{float:right;padding:.1rem .4rem;line-height:1.25;touch-action:none;cursor:grab}button.node-move:active{cursor:grabbing}label.search{display:flex;align-items:center;gap:.5rem}input[type=search]{background:#101722;color:inherit;border:1px solid #62748e;border-radius:.4rem;padding:.55rem}details{border:1px solid #42516a;border-radius:.65rem;margin:.8rem 0;padding:.8rem 1rem;background:#182438}
summary{cursor:pointer;font-size:1.15rem;font-weight:650}.function{margin-left:1rem;background:#1e2e41}.node{padding:.7rem;margin:.5rem 0;background:#24344a;border-left:3px solid #8fdcd7;border-radius:.3rem}.graph-viewport{max-width:100%;overflow:auto;border:1px solid #42516a;border-radius:.4rem;margin:.6rem 0}.graph-viewport > ol{box-sizing:border-box;position:relative;min-width:0;min-height:0;list-style:none;margin:0;padding:0;transform:scale(var(--graph-scale,var(--graph-zoom,1)));transform-origin:top left}.graph-viewport > ol > .graph-node,.graph-viewport > ol > li[data-layout-address]{position:absolute;z-index:1;box-sizing:border-box;left:var(--node-x);top:var(--node-y);width:220px;margin:0;padding:.7rem;background:#24344a;border:1px solid #62748e;border-left:3px solid #8fdcd7;border-radius:.4rem}.graph-links{position:absolute;z-index:2;inset:0;width:100%;height:100%;overflow:visible;pointer-events:none}.graph-links marker path{fill:#dce7f4}.graph-edge{fill:none;stroke:#69cfc2;stroke-width:2.5}.graph-edge-completion{stroke:#f4bd54;stroke-dasharray:8 6}.graph-edge-return-barrier{stroke:#98a7bd;stroke-dasharray:3 6}.graph-inputs{border-left-color:#90b8ff!important}.graph-inputs strong{display:block}.graph-legend{margin:.4rem 0;color:#c2cede;font-size:.95rem}#graph-inspector{border:1px solid #62748e;border-radius:.6rem;padding:.7rem 1rem;margin:.8rem 0;background:#182438}#graph-inspector h2{font-size:1rem;margin:.1rem 0 .4rem}.source-inspector{padding:.7rem;background:#101722;border-radius:.4rem;overflow:auto}.source-inspector code{white-space:pre-wrap}.node-kind{display:inline-block;margin:0 0 .35rem;padding:.08rem .45rem;border:1px solid #7f90a8;border-radius:999px;color:#d2dceb;font-size:.68rem;font-weight:700;letter-spacing:.03em}.node-decision{border-radius:2rem!important;border-color:#e8b953!important}.node-branch{border-radius:0!important;border-style:double!important;border-width:3px!important}.node-result{border-radius:1.5rem!important;border-style:dashed!important}.node-collection{border-radius:1rem .2rem 1rem .2rem!important;border-bottom-width:4px!important}.node-external-operation{border-top:4px double #e89975!important;border-bottom:4px double #e89975!important}.node-function-call{box-shadow:inset 5px 0 #8fdcd7}.node-operation{border-left-color:#98a7bd!important}.node-input{border-radius:.2rem 1.2rem .2rem 1.2rem!important}.node-return{border-radius:1.5rem!important;border-color:#98a7bd!important}
small{display:block;color:#b7c2d2}.diagram-mode-controls{display:flex;gap:.45rem;flex-wrap:wrap;margin:.35rem 0}.diagram-mode-controls button{font-size:.85rem;padding:.35rem .6rem}.unverified{font-size:.7em;color:#ffd08a;margin-left:.5em}.stale{font-size:.7em;color:#ff9a9a;margin-left:.5em}.generated{font-size:.65em;color:#92c6ff;margin-left:.5em;font-weight:500}.project-overview{margin:1rem 0 1.5rem}.graph-diagram{margin:.5rem 0}.project-overview-graph .project-function{min-height:110px}.project-overview-graph .project-entry{border-color:#f4bd54;border-left-color:#f4bd54}.graph-edge-call{stroke:#f4bd54;stroke-width:3}.technical{display:none;color:#9ed7ee;white-space:pre-wrap;overflow-wrap:anywhere}
[data-graph-mode="details"] .technical{display:block}#inspector-technical:not([hidden]){display:block}body[data-projection="flow"] .data,body[data-projection="data"] .flow{display:none}
code{font:14px/1.5 ui-monospace,monospace}ol{padding-left:1.5rem}#graph-breadcrumbs ol{display:flex;flex-wrap:wrap;gap:.4rem;list-style:none;padding:0;margin:0}#graph-breadcrumbs button{padding:.25rem .5rem}[hidden]{display:none!important}
</style></head><body data-mode="prose" data-projection="flow" data-graph-zoom="1"><header><h1>Граф AgentLang</h1><p>Сначала показана общая карта вызовов проекта. Нажмите функцию, чтобы открыть её блок-схему; затем переходите к вызываемым функциям и обработчикам.</p></header>
<nav aria-label="Управление графом"><label class="search">Поиск <input id="graph-search" type="search" aria-label="Поиск по названию или символу"></label>
<span id="search-status" role="status" aria-live="polite"></span>
<button type="button" id="graph-up" aria-label="Up to containing scope" disabled>Up</button>
<button type="button" id="graph-back" aria-label="Back" disabled>Back</button>
<button type="button" id="graph-forward" aria-label="Forward" disabled>Forward</button>
<button type="button" data-set-projection="flow" aria-pressed="true">Порядок выполнения</button>
<button type="button" data-set-projection="data" aria-pressed="false">Потоки данных</button>
<button type="button" id="graph-zoom-out" aria-label="Zoom out">−</button><span id="graph-zoom-value" role="status" aria-live="polite">100%</span><button type="button" id="graph-zoom-in" aria-label="Zoom in">+</button>
<span id="layout-save-status" role="status" aria-live="polite"></span>
<button type="button" id="save-presentation-layout">Сохранить расположение</button></nav>
<p class="graph-legend">Сплошная линия — зависимость данных; пунктирная линия — порядок выполнения или барьер возврата; стрелка показывает направление вызова, две стрелки — значение возвращается вызывающей функции.</p>
<nav id="graph-breadcrumbs" aria-label="Navigation breadcrumb"><ol></ol></nav><nav id="graph-text-outline" aria-label="Text outline"><details><summary>Text outline</summary><ol id="graph-outline-list"></ol></details></nav><main>
<aside id="graph-inspector" aria-labelledby="inspector-heading" aria-live="polite"><h2 id="inspector-heading">Selection</h2>
<p id="inspector-title">Select a graph block.</p><p id="inspector-rationale"></p>
<button type="button" id="inspector-show-source" aria-expanded="false" aria-controls="inspector-source" hidden>Показать исходный код блока</button>
<pre id="inspector-source" class="source-inspector" hidden><code></code></pre>
<pre id="inspector-technical" class="technical" hidden><code></code></pre></aside>"#,
    );
    project_description_html(&mut html, snapshot, &context);
    project_overview_html(&mut html, snapshot, &context);
    for module in project.modules.values() {
        let (fallback_title, fallback_rationale) = module_fallback(module);
        let _ = write!(
            html,
            "<details class=\"module\" data-scope-anchor=\"{}\"><summary><span class=\"prose\">{}</span><small class=\"prose\">{}</small>\
            <code class=\"technical\">{}</code></summary>",
            escaped(&module_dom_id(&module.name)),
            label(&context, &module.name, "module", &fallback_title),
            rationale(&context, &module.name, "module", &fallback_rationale),
            escaped(&module.name)
        );
        html.push_str(&format!(
            "<span class=\"module-anchor\" id=\"{}\"></span>",
            escaped(&module_dom_id(&module.name))
        ));
        function_html(&mut html, project, module, snapshot, &context);
        html.push_str("</details>");
    }
    html.push_str("</main><script type=\"application/json\" id=\"presentation-layout\">");
    let safe_layout_json = layout
        .to_json()
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    html.push_str(&safe_layout_json);
    html.push_str(
        r#"</script><script>
const initialPresentationLayout=JSON.parse(document.getElementById('presentation-layout').textContent);
const liveViewer=location.protocol==='http:'&&location.pathname==='/__agentlang/view';
function layoutGraphStage(viewport){
 const stage=viewport.querySelector(':scope > ol');
 if(!stage)return;
 let width=0;
 let height=0;
 for(const node of stage.querySelectorAll(':scope > [data-layout-address]')){
  const nodeWidth=node.offsetWidth||220;
  const nodeHeight=node.offsetHeight||100;
  width=Math.max(width,Number(node.dataset.layoutX)+nodeWidth+24);
  height=Math.max(height,Number(node.dataset.layoutY)+nodeHeight+24);
 }
 const contentWidth=Math.max(1,width);
 const availableWidth=viewport.clientWidth||window.innerWidth;
 const fit=Math.min(1,availableWidth/contentWidth);
 const scale=fit*Number(document.body.dataset.graphZoom??1);
 stage.dataset.graphScale=String(scale);
 stage.style.setProperty('--graph-scale',String(scale));
 stage.style.width=`${contentWidth}px`;
 stage.style.height=`${Math.max(180,height)}px`;
}
function resizeGraphStages(){
 for(const viewport of document.querySelectorAll('[data-layout-stage]'))
  layoutGraphStage(viewport);
 drawGraphEdges();
}
function graphEdgeSides(from,to){
 const source=from.getBoundingClientRect(),target=to.getBoundingClientRect();
 const dx=target.left+target.width/2-source.left-source.width/2;
 const dy=target.top+target.height/2-source.top-source.height/2;
 if(Math.abs(dx)>=Math.abs(dy))return dx>=0?['right','left']:['left','right'];
 return dy>=0?['bottom','top']:['top','bottom'];
}
function graphEdgeCoordinates(svg,from,to,startOffset,endOffset){
 const scale=Number(svg.parentElement?.dataset.graphScale??1);
 const origin=svg.getBoundingClientRect();
 const source=from.getBoundingClientRect(),target=to.getBoundingClientRect();
 const x1=(source.left+source.width/2-origin.left)/scale;
 const y1=(source.top+source.height/2-origin.top)/scale;
 const x2=(target.left+target.width/2-origin.left)/scale;
 const y2=(target.top+target.height/2-origin.top)/scale;
 const horizontal=Math.abs(y2-y1)<Math.abs(x2-x1);
 const direction=Math.sign(horizontal?x2-x1:y2-y1)||1;
 if(horizontal)return {horizontal,startX:x1+direction*(source.width/scale/2),startY:y1+startOffset/scale,endX:x2-direction*(target.width/scale/2),endY:y2+endOffset/scale};
 return {horizontal,startX:x1+startOffset/scale,startY:y1+direction*(source.height/scale/2),endX:x2+endOffset/scale,endY:y2-direction*(target.height/scale/2)};
}
function graphEdgePath(svg,from,to,startOffset,endOffset){
 const edge=graphEdgeCoordinates(svg,from,to,startOffset,endOffset);
 if(edge.horizontal){
  const bend=(edge.startX+edge.endX)/2;
  return `M ${edge.startX} ${edge.startY} C ${bend} ${edge.startY}, ${bend} ${edge.endY}, ${edge.endX} ${edge.endY}`;
 }
 const bend=(edge.startY+edge.endY)/2;
 return `M ${edge.startX} ${edge.startY} C ${edge.startX} ${bend}, ${edge.endX} ${bend}, ${edge.endX} ${edge.endY}`;
}
function addGraphEndpoint(groups,edge,node,side,other,kind){
 const key=`${node.dataset.layoutAddress}|${side}`;
 if(!groups.has(key))groups.set(key,[]);
 groups.get(key).push({edge,node,side,other:other.dataset.layoutAddress,kind});
}
function setGraphEndpointOffsets(endpoints,offsets){
 endpoints.sort((a,b)=>a.kind.localeCompare(b.kind)||a.other.localeCompare(b.other)||a.edge.dataset.from.localeCompare(b.edge.dataset.from)||a.edge.dataset.to.localeCompare(b.edge.dataset.to));
 const side=endpoints[0].side;
 const bounds=endpoints[0].node.getBoundingClientRect();
 const extent=(side==='left'||side==='right')?bounds.height:bounds.width;
 const spacing=endpoints.length>1?Math.min(18,Math.max(0,extent-32)/(endpoints.length-1)):0;
 endpoints.forEach((endpoint,index)=>offsets.get(endpoint.edge)[endpoint.kind]=(index-(endpoints.length-1)/2)*spacing);
}
function graphEndpointOffsets(edges,nodes){
 const groups=new Map(),offsets=new Map();
 for(const edge of edges){
  if(edge.hidden)continue;
  const from=nodes.get(edge.dataset.from),to=nodes.get(edge.dataset.to);
  const [startSide,endSide]=graphEdgeSides(from,to);
  offsets.set(edge,{start:0,end:0});
  addGraphEndpoint(groups,edge,from,startSide,to,'start');
  addGraphEndpoint(groups,edge,to,endSide,from,'end');
 }
 for(const endpoints of groups.values())setGraphEndpointOffsets(endpoints,offsets);
 return offsets;
}
function drawGraphEdges(){
 for(const viewport of document.querySelectorAll('[data-layout-stage]')){
  const stage=viewport.querySelector(':scope > ol');
  const svg=stage?.querySelector(':scope > svg.graph-links');
  if(!stage||!svg)continue;
  const nodes=new Map([...stage.querySelectorAll(':scope > [data-layout-address]')].map(node=>[node.dataset.layoutAddress,node]));
  const edges=[...svg.querySelectorAll('path.graph-edge')];
  for(const edge of edges){
   const from=nodes.get(edge.dataset.from),to=nodes.get(edge.dataset.to);
   edge.hidden=Boolean(!from||!to||!from.getClientRects().length||!to.getClientRects().length);
  }
  const offsets=graphEndpointOffsets(edges,nodes);
  for(const edge of edges){
   if(edge.hidden)continue;
   const endpoint=offsets.get(edge);
   edge.setAttribute('d',graphEdgePath(svg,nodes.get(edge.dataset.from),nodes.get(edge.dataset.to),endpoint.start,endpoint.end));
  }
 }
}
resizeGraphStages();
window.addEventListener('resize',resizeGraphStages);
function applyGraphZoom(value){
 const zoom=Math.max(0.5,Math.min(2,Math.round(value*100)/100));
 document.body.dataset.graphZoom=String(zoom);
 document.getElementById('graph-zoom-value').textContent=`${Math.round(zoom*100)}%`;
 resizeGraphStages();
}
function setGraphZoom(value){
 applyGraphZoom(value);
 saveCurrentRouteView();
}
for(const button of document.querySelectorAll('#graph-zoom-in,#graph-zoom-out')){
 button.addEventListener('click',()=>{
  const direction=button.id==='graph-zoom-in'?1:-1;
  setGraphZoom(Number(document.body.dataset.graphZoom)+direction*0.25);
 });
}
function setGraphNodePosition(node,x,y){
 const nextX=Math.max(0,Math.min(100000,Math.round(x)));
 const nextY=Math.max(0,Math.min(100000,Math.round(y)));
 node.dataset.layoutX=String(nextX);
 node.dataset.layoutY=String(nextY);
 node.style.setProperty('--node-x',`${nextX}px`);
 node.style.setProperty('--node-y',`${nextY}px`);
 resizeGraphStages();
 schedulePresentationLayoutSave();
}
function presentationLayoutDocument(){
 const positions=JSON.parse(JSON.stringify(initialPresentationLayout.positions??{}));
 for(const projection of ['overview','flow','data']){
  positions[projection]??={};
  for(const node of document.querySelectorAll(`[data-layout-projection="${projection}"][data-layout-address]`))
   positions[projection][node.dataset.layoutAddress]={x:Number(node.dataset.layoutX),y:Number(node.dataset.layoutY)};
 }
 return {schema:1,positions};
}
async function savePresentationLayout(){
 const payload=JSON.stringify(presentationLayoutDocument(),null,2);
 const status=document.getElementById('layout-save-status');
 if(liveViewer){
  try{
   const response=await fetch('/__agentlang/layout',{
    method:'PUT',headers:{'Content-Type':'application/json'},body:payload
   });
   if(!response.ok)throw new Error(`HTTP ${response.status}`);
   status.textContent='Раскладка сохранена.';
  }catch(error){
   status.textContent=`Не удалось сохранить раскладку: ${error.message}`;
  }
  return;
 }
 const url=URL.createObjectURL(new Blob([payload],{type:'application/json'}));
 const download=document.createElement('a');
 download.href=url;
 download.download='agentlang-presentation.json';
 download.click();
 setTimeout(()=>URL.revokeObjectURL(url),0);
 status.textContent='Presentation layout download started.';
}
let presentationSaveTimer=null;
function schedulePresentationLayoutSave(){
 if(!liveViewer)return;
 clearTimeout(presentationSaveTimer);
 document.getElementById('layout-save-status').textContent='Сохраняю раскладку…';
 presentationSaveTimer=setTimeout(()=>{void savePresentationLayout();},250);
}
document.getElementById('save-presentation-layout').addEventListener('click',savePresentationLayout);
if(liveViewer){
 document.getElementById('layout-save-status').textContent='Перемещения сохраняются автоматически.';
 document.getElementById('save-presentation-layout').hidden=true;
}
for(const handle of document.querySelectorAll('button[data-layout-handle]')){
 let drag=null;
 handle.addEventListener('pointerdown',event=>{
  if(event.button!==0)return;
  const node=handle.closest('[data-layout-address]');
  if(!node)return;
  drag={pointerId:event.pointerId,startX:event.clientX,startY:event.clientY,
   nodeX:Number(node.dataset.layoutX),nodeY:Number(node.dataset.layoutY)};
  handle.setPointerCapture(event.pointerId);
  event.preventDefault();
 });
 handle.addEventListener('pointermove',event=>{
  if(!drag||drag.pointerId!==event.pointerId)return;
  const node=handle.closest('[data-layout-address]');
  const scale=Number(node?.parentElement?.dataset.graphScale??1);
  setGraphNodePosition(node,
   drag.nodeX+(event.clientX-drag.startX)/scale,drag.nodeY+(event.clientY-drag.startY)/scale);
 });
 handle.addEventListener('pointerup',()=>{drag=null;});
 handle.addEventListener('pointercancel',()=>{drag=null;});
 handle.addEventListener('keydown',event=>{
  const directions={ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]};
  const direction=directions[event.key];
  if(!direction)return;
  event.preventDefault();
  const node=handle.closest('[data-layout-address]');
  const step=event.shiftKey?1:12;
  setGraphNodePosition(node,
   Number(node.dataset.layoutX)+direction[0]*step,
   Number(node.dataset.layoutY)+direction[1]*step);
 });
}
function setDiagramMode(diagram,mode){
 if(!diagram||!['prose','details'].includes(mode))return;
 diagram.dataset.graphMode=mode;
 for(const button of diagram.querySelectorAll('button[data-set-mode]'))
  button.setAttribute('aria-pressed',String(button.dataset.setMode===mode));
 resizeGraphStages();
 if(activeDiagram()===diagram)document.body.dataset.mode=mode;
 updateInspector();
 renderTextOutline();
}
function diagramForAnchor(anchor,projection=document.body.dataset.projection){
 const target=anchor?document.getElementById(anchor):null;
 const directDiagram=target?.closest('.graph-diagram');
 if(directDiagram?.dataset.diagramProjection===projection)return directDiagram;
 const overview=target?.closest('.project-overview');
 if(overview)return overview;
 const fn=target?.closest('details.function');
 return fn?.querySelector(`.graph-diagram[data-diagram-projection="${projection}"]`)??
  document.querySelector('.project-overview');
}
function activeDiagram(){
 const anchor=routeIndex<0?null:routeAnchors[routeIndex];
 return diagramForAnchor(anchor)??document.querySelector('.project-overview');
}
function syncActiveDiagramMode(){
 document.body.dataset.mode=activeDiagram()?.dataset.graphMode??'prose';
 updateInspector();
}
for(const button of document.querySelectorAll('button[data-set-mode]')){
 button.addEventListener('click',()=>{
  const diagram=button.closest('.graph-diagram,.project-overview');
  setDiagramMode(diagram,button.dataset.setMode);
  if(activeDiagram()===diagram)saveCurrentRouteView();
 });
}
for(const button of document.querySelectorAll('button[data-set-projection]')){
 button.addEventListener('click',()=>{
  document.body.dataset.projection=button.dataset.setProjection;
  for(const peer of document.querySelectorAll('button[data-set-projection]'))
   peer.setAttribute('aria-pressed',String(peer===button));
  syncActiveDiagramMode();
  resizeGraphStages(); saveCurrentRouteView(); renderTextOutline();
 });
}
const upButton=document.getElementById('graph-up');
const backButton=document.getElementById('graph-back');
const forwardButton=document.getElementById('graph-forward');
const breadcrumbs=document.querySelector('#graph-breadcrumbs ol');
history.scrollRestoration='manual';
function graphStageKey(stage){
 const anchor=stage.closest('details.function')?.querySelector(':scope > .function-anchor')?.id??
  (stage.dataset.layoutStage==='overview'?'project':'unknown');
 return `${anchor}:${stage.dataset.layoutStage}`;
}
function captureGraphPan(){
 const pan={};
 for(const stage of document.querySelectorAll('[data-layout-stage]'))
  pan[graphStageKey(stage)]={left:stage.scrollLeft,top:stage.scrollTop};
 return pan;
}
function restoreGraphPan(pan){
 for(const stage of document.querySelectorAll('[data-layout-stage]')){
  const position=pan[graphStageKey(stage)]??{left:0,top:0};
  stage.scrollLeft=position.left;
  stage.scrollTop=position.top;
 }
}
let routeAnchors=[];
let routeProjections=[];
let routeViews=[];
let routeIndex=-1;
function selectedLocationAnchor(){
 return selectedButton?.closest('[data-node]')?.id??
  selectedPort?.closest('[data-port]')?.id??
  selectedScope?.querySelector(':scope > .function-anchor,:scope > .module-anchor')?.id??null;
}
function captureRouteView(){
 return {
  projection:document.body.dataset.projection,
  mode:activeDiagram()?.dataset.graphMode??'prose',
  expanded:[...document.querySelectorAll('details[open][data-scope-anchor]')].map(scope=>scope.dataset.scopeAnchor),
  outlineOpen:document.querySelector('#graph-text-outline > details')?.open??false,
  zoom:Number(document.body.dataset.graphZoom??1),
  pan:captureGraphPan(),
  selectedAnchor:selectedLocationAnchor(),
  scrollX:window.scrollX,
  scrollY:window.scrollY
 };
}
function routeHistoryState(anchor,index){
 return {
  ...history.state,
  anchor,
  routeIndex:index,
  ...routeViews[index],
  routeAnchors:[...routeAnchors],
  routeProjections:[...routeProjections],
  routeViews:routeViews.map(view=>view?{...view}:view)
 };
}
function hasRouteHistoryState(state){
 const anchors=state?.routeAnchors;
 const projections=state?.routeProjections;
 const views=state?.routeViews;
 const index=state?.routeIndex;
 return Array.isArray(anchors)&&anchors.length>0&&Array.isArray(projections)&&Array.isArray(views)&&
  anchors.length===projections.length&&anchors.length===views.length&&Number.isInteger(index)&&
  index>=0&&index<anchors.length&&anchors[index]===state.anchor&&views.every(view=>view&&typeof view==='object');
}
function saveCurrentRouteView(){
 if(routeIndex<0)return;
 const view=captureRouteView();
 routeViews[routeIndex]=view;
 routeProjections[routeIndex]=view.projection;
 history.replaceState(routeHistoryState(routeAnchors[routeIndex],routeIndex),'',location.hash);
}
function restoreProjection(projection){
 if(projection!=='flow'&&projection!=='data')return;
 document.body.dataset.projection=projection;
 for(const button of document.querySelectorAll('button[data-set-projection]'))
  button.setAttribute('aria-pressed',String(button.dataset.setProjection===projection));
}
function breadcrumbLabel(target,anchor){
 if(!target)return 'Stale location';
 const node=target.matches('[data-node]')?target:target.closest('[data-node]');
 const nodeButton=node?.querySelector(':scope > button[data-select-node]');
 if(nodeButton)return nodeButton.textContent.trim();
 const portTarget=target.matches('[data-port]')?target:target.closest('[data-port]');
 const portButton=portTarget?.querySelector(':scope > button[data-select-port]');
 if(portButton)return portButton.textContent.trim();
 const scope=target.closest('details.function,details.module');
 return scope?.querySelector(':scope > summary .prose')?.textContent.trim()??'Graph location';
}
function updateBreadcrumbs(){
 breadcrumbs.replaceChildren();
 routeAnchors.forEach((anchor,index)=>{
  const item=document.createElement('li');
  const button=document.createElement('button');
  button.type='button';
  button.textContent=breadcrumbLabel(document.getElementById(anchor),anchor);
  button.disabled=index===routeIndex;
  button.addEventListener('click',()=>history.go(index-routeIndex));
  item.append(button);
  breadcrumbs.append(item);
 });
}
function restoreLocation(anchor,scroll=true){
 const target=document.getElementById(anchor);
 if(!target){showStaleLocation(anchor);return;}
 for(let parent=target.parentElement;parent;parent=parent.parentElement)
  if(parent instanceof HTMLDetailsElement) parent.open=true;
 resizeGraphStages();
 selectInspectorFromAnchor(anchor);
 const focusTarget=target.matches('[data-node]')
  ? target.querySelector(':scope > button[data-select-node]')
  : target.matches('[data-port]')
   ? target.querySelector(':scope > button[data-select-port]')
   : target.closest('details.function,details.module')?.querySelector(':scope > summary');
 focusTarget?.focus({preventScroll:true});
 if(scroll)target.scrollIntoView({block:'center'});
}
function restoreRouteView(state,anchor){
 const view=state??routeViews[routeIndex]??{};
 restoreProjection(view.projection??routeProjections[routeIndex]);
 setDiagramMode(diagramForAnchor(anchor,view.projection??routeProjections[routeIndex]),
  view.mode??diagramForAnchor(anchor,view.projection??routeProjections[routeIndex])?.dataset.graphMode??'prose');
 const expanded=new Set(view.expanded??[]);
 for(const scope of document.querySelectorAll('details[data-scope-anchor]'))
  scope.open=expanded.has(scope.dataset.scopeAnchor);
 const outline=document.querySelector('#graph-text-outline > details');
 if(outline)outline.open=Boolean(view.outlineOpen);
 applyGraphZoom(view.zoom??1);
 restoreGraphPan(view.pan??{});
 restoreLocation(anchor,false);
 if(view.selectedAnchor&&view.selectedAnchor!==anchor){
  if(document.getElementById(view.selectedAnchor))selectInspectorFromAnchor(view.selectedAnchor);
  else showStaleLocation(view.selectedAnchor);
 }
 window.scrollTo(view.scrollX??0,view.scrollY??0);
}
function updateNavigationControls(){
 backButton.disabled=routeIndex<=0;
 forwardButton.disabled=routeIndex<0||routeIndex>=routeAnchors.length-1;
 const current=routeIndex<0?null:document.getElementById(routeAnchors[routeIndex]);
 const moduleScope=current?.closest('details.module');
 const functionScope=current?.closest('details.function');
 const functionAnchor=functionScope?.querySelector(':scope > .function-anchor');
 const moduleAnchor=moduleScope?.querySelector(':scope > .module-anchor');
 const upTarget=functionAnchor&&current!==functionAnchor?functionAnchor:moduleAnchor;
 upButton.disabled=!upTarget||upTarget.id===current?.id;
 upButton.dataset.target=upTarget?.id??'';
 updateBreadcrumbs();
}
function replaceCurrentRoute(anchor){
 if(routeIndex<0){
  routeAnchors=[anchor];
  routeProjections=[document.body.dataset.projection];
  routeViews=[captureRouteView()];
  routeIndex=0;
 }else{
  saveCurrentRouteView();
  routeAnchors[routeIndex]=anchor;
  routeProjections[routeIndex]=document.body.dataset.projection;
 }
 routeAnchors=routeAnchors.slice(0,routeIndex+1);
 routeProjections=routeProjections.slice(0,routeIndex+1);
 routeViews=routeViews.slice(0,routeIndex+1);
 history.replaceState(routeHistoryState(anchor,routeIndex),'','#'+anchor);
 updateNavigationControls();
}
function navigateTo(anchor){
 if(!anchor)return;
 saveCurrentRouteView();
 const previousIndex=routeIndex;
 routeAnchors=routeAnchors.slice(0,routeIndex+1);
 routeProjections=routeProjections.slice(0,routeIndex+1);
 routeViews=routeViews.slice(0,routeIndex+1);
 routeAnchors.push(anchor);
 routeProjections.push(document.body.dataset.projection);
 routeIndex=routeAnchors.length-1;
 routeViews.push({projection:routeProjections[routeIndex],expanded:[],scrollX:window.scrollX,scrollY:window.scrollY});
 if(previousIndex>=0)
  history.replaceState(routeHistoryState(routeAnchors[previousIndex],previousIndex),'','#'+routeAnchors[previousIndex]);
 history.pushState(routeHistoryState(anchor,routeIndex),'','#'+anchor);
 restoreLocation(anchor);
 saveCurrentRouteView();
 updateNavigationControls();
}
for(const link of document.querySelectorAll('a[data-callback-link],a[data-call-link]')){
 link.addEventListener('click',event=>{
  event.preventDefault();
  const targetId=link.getAttribute('href').slice(1);
  const callerId=document.body.dataset.projection==='data'
   ? link.dataset.callSiteDataId : link.dataset.callSiteId;
  const caller=document.getElementById(callerId);
  if(caller) replaceCurrentRoute(caller.id);
  navigateTo(targetId);
 });
}
upButton.addEventListener('click',()=>navigateTo(upButton.dataset.target));
backButton.addEventListener('click',()=>{saveCurrentRouteView();history.back();});
forwardButton.addEventListener('click',()=>history.forward());
window.addEventListener('popstate',event=>{
 if(routeIndex>=0)routeViews[routeIndex]=captureRouteView();
 const routeStateIndex=event.state?.routeIndex;
 if(hasRouteHistoryState(event.state)){
  routeAnchors=[...event.state.routeAnchors];
  routeProjections=[...event.state.routeProjections];
  routeViews=event.state.routeViews.map(view=>({...view}));
  routeIndex=routeStateIndex;
  const savedView=routeViews[routeIndex];
  routeProjections[routeIndex]=event.state.projection??routeProjections[routeIndex];
  routeViews[routeIndex]={
   ...savedView,
   projection:event.state.projection??savedView.projection,
   expanded:event.state.expanded??savedView.expanded??[],
   scrollX:event.state.scrollX??savedView.scrollX??window.scrollX,
   scrollY:event.state.scrollY??savedView.scrollY??window.scrollY
  };
  restoreRouteView(routeViews[routeIndex],event.state.anchor);
 }else if(Number.isInteger(routeStateIndex)&&routeStateIndex>=0&&routeStateIndex<routeAnchors.length&&routeAnchors[routeStateIndex]===event.state.anchor){
  routeIndex=routeStateIndex;
  routeViews[routeIndex]=event.state;
  routeProjections[routeIndex]=event.state.projection??routeProjections[routeIndex]??document.body.dataset.projection;
  restoreRouteView(event.state,event.state.anchor);
 }else if(location.hash){
  const anchor=location.hash.slice(1);
  const target=document.getElementById(anchor);
  const stateMatchesAnchor=event.state?.anchor===anchor;
  const projection=stateMatchesAnchor&&event.state?.projection?event.state.projection:(
   anchor.startsWith('node-data-')||target?.matches('[data-port]')?'data':'flow');
  routeAnchors=[anchor];
  routeProjections=[projection];
  routeViews=[stateMatchesAnchor?{...event.state,projection}:{projection,expanded:[],scrollX:window.scrollX,scrollY:window.scrollY}];
  routeIndex=0;
  restoreRouteView(routeViews[0],anchor);
 }else{
  routeAnchors=[];
  routeProjections=[];
  routeViews=[];
  routeIndex=-1;
 }
 updateNavigationControls();
});
updateNavigationControls();
const inspectorTitle=document.getElementById('inspector-title');
const inspectorRationale=document.getElementById('inspector-rationale');
const inspectorTechnical=document.getElementById('inspector-technical');
const inspectorCode=inspectorTechnical.querySelector('code');
const inspectorShowSource=document.getElementById('inspector-show-source');
const inspectorSource=document.getElementById('inspector-source');
const inspectorSourceCode=inspectorSource.querySelector('code');
let selectedButton=null;
let selectedScope=null;
let selectedPort=null;
let staleAnchor=null;
let sourceOwner=null;
function inspectorDiagram(){
 if(selectedButton)return selectedButton.closest('.graph-diagram,.project-overview');
 if(selectedPort)return selectedPort.closest('.graph-diagram,.project-overview');
 if(selectedScope?.classList.contains('function'))
  return selectedScope.querySelector(`.graph-diagram[data-diagram-projection="${document.body.dataset.projection}"]`);
 if(staleAnchor)return diagramForAnchor(staleAnchor);
 return activeDiagram();
}
function updateInspector(){
 const source=selectedButton?.dataset.selectionSource??'';
 if(sourceOwner!==selectedButton){
  inspectorSource.hidden=true;
  inspectorShowSource.textContent='Показать исходный код блока';
 }
 sourceOwner=selectedButton;
 inspectorShowSource.hidden=!source;
 inspectorSourceCode.textContent=source;
 inspectorShowSource.setAttribute('aria-expanded',String(!inspectorSource.hidden));
 const hasSelection=Boolean(selectedButton||selectedScope||selectedPort||staleAnchor);
 inspectorTechnical.hidden=!hasSelection||inspectorDiagram()?.dataset.graphMode!=='details';
 if(staleAnchor){
  inspectorTitle.textContent='Stale graph location';
  inspectorRationale.textContent='This location is no longer present in the current graph.';
  inspectorCode.textContent=staleAnchor;
  return;
 }
 if(selectedButton){
  const node=selectedButton.closest('[data-node]');
  inspectorTitle.textContent=selectedButton.textContent.trim();
  inspectorRationale.textContent=selectedButton.dataset.selectionRationale||'Для этого элемента нет дополнительного пояснения.';
  inspectorCode.textContent=node?.querySelector(':scope > .technical')?.textContent.trim()??'';
  return;
 }
 if(selectedPort){
  inspectorTitle.textContent=selectedPort.dataset.selectPort;
  inspectorRationale.textContent='This typed port connects a function or node to its input or output.';
  inspectorCode.textContent=`${selectedPort.dataset.selectPort}: ${selectedPort.closest('[data-port]')?.dataset.portType??'unknown'}`;
  return;
 }
 if(selectedScope){
  const summary=selectedScope.querySelector(':scope > summary');
  inspectorTitle.textContent=summary?.querySelector(':scope > .prose')?.textContent.trim()??'Selected scope';
  inspectorRationale.textContent=summary?.querySelector(':scope > small.prose')?.textContent.trim()??'';
  inspectorCode.textContent=[
   summary?.querySelector(':scope > code.technical')?.textContent,
   ...Array.from(selectedScope.querySelectorAll(':scope > p.technical'),paragraph=>paragraph.textContent),
   selectedScope.querySelector(':scope > pre.source code')?.textContent
  ].filter(Boolean).join('\n\n');
  return;
 }
 inspectorTitle.textContent='Select a graph block.';
 inspectorRationale.textContent='';
 inspectorCode.textContent='';
}
inspectorShowSource.addEventListener('click',()=>{
 inspectorSource.hidden=!inspectorSource.hidden;
 inspectorShowSource.setAttribute('aria-expanded',String(!inspectorSource.hidden));
 inspectorShowSource.textContent=inspectorSource.hidden?'Показать исходный код блока':'Скрыть исходный код блока';
});
function showStaleLocation(anchor){
 selectedButton=null;
 selectedScope=null;
 selectedPort=null;
 staleAnchor=anchor;
 for(const peer of document.querySelectorAll('button[data-select-node]'))
  peer.setAttribute('aria-pressed','false');
 for(const peer of document.querySelectorAll('button[data-select-port]'))
  peer.setAttribute('aria-pressed','false');
 updateInspector();
}
function selectScope(scope){
 selectedButton=null;
 selectedScope=scope;
 selectedPort=null;
 staleAnchor=null;
 for(const peer of document.querySelectorAll('button[data-select-node]'))
  peer.setAttribute('aria-pressed','false');
 for(const peer of document.querySelectorAll('button[data-select-port]'))
  peer.setAttribute('aria-pressed','false');
 updateInspector();
}
function selectFunction(functionScope){selectScope(functionScope);}
function selectModule(moduleScope){selectScope(moduleScope);}
function selectNode(button){
 selectedButton=button;
 selectedScope=null;
 selectedPort=null;
 staleAnchor=null;
 for(const peer of document.querySelectorAll('button[data-select-node]'))
  peer.setAttribute('aria-pressed',String(peer===button));
 for(const peer of document.querySelectorAll('button[data-select-port]'))
  peer.setAttribute('aria-pressed','false');
 updateInspector();
}
function drillNode(button){
 const target=button.dataset.drillTarget;
 if(!target)return;
 const callSite=button.closest('[data-node]')?.id;
 if(callSite)replaceCurrentRoute(callSite);
 navigateTo(target);
}
function selectInspectorFromAnchor(anchor){
 const target=document.getElementById(anchor);
 if(!target)return;
 const portTarget=target.matches('[data-port]')?target:target.closest('[data-port]');
 const portButton=portTarget?.querySelector(':scope > button[data-select-port]');
 if(portButton){
  selectedButton=null;selectedScope=null;selectedPort=portButton;staleAnchor=null;
  for(const peer of document.querySelectorAll('button[data-select-node]'))
   peer.setAttribute('aria-pressed','false');
  for(const peer of document.querySelectorAll('button[data-select-port]'))
   peer.setAttribute('aria-pressed',String(peer===portButton));
  updateInspector();
  return;
 }
 const nodeContainer=target.matches('[data-node]')?target:target.closest('[data-node]');
 const nodeButton=nodeContainer?.querySelector(':scope > button[data-select-node]');
 if(nodeButton){selectedButton=nodeButton;selectedScope=null;selectedPort=null;staleAnchor=null;}
 else{
  const functionScope=target.closest('details.function');
  const moduleScope=target.closest('details.module');
  if(functionScope) selectFunction(functionScope);
  else if(moduleScope) selectModule(moduleScope);
  return;
 }
 for(const peer of document.querySelectorAll('button[data-select-node]'))
  peer.setAttribute('aria-pressed',String(peer===nodeButton));
 updateInspector();
}
for(const button of document.querySelectorAll('button[data-select-node]')){
 button.setAttribute('aria-pressed','false');
 button.addEventListener('click',()=>{
  if(button.dataset.drillOnClick==='true')drillNode(button);
  else selectNode(button);
 });
 button.addEventListener('keydown',event=>{
  if(event.key==='Enter'&&button.dataset.drillTarget){event.preventDefault();drillNode(button);}
 });
 if(button.dataset.drillOnClick!=='true')button.addEventListener('dblclick',()=>drillNode(button));
}
for(const button of document.querySelectorAll('button[data-select-port]')){
 button.addEventListener('click',()=>{
  const target=button.closest('[data-port]');
  if(target)navigateTo(target.id);
 });
}
for(const scope of document.querySelectorAll('details.module,details.function')){
 scope.querySelector(':scope > summary')?.addEventListener('click',()=>{
  if(scope.classList.contains('function')) selectFunction(scope);
  else selectModule(scope);
 });
}
for(const scope of document.querySelectorAll('details[data-scope-anchor]'))
 scope.addEventListener('toggle',()=>{
  if(scope.open)requestAnimationFrame(resizeGraphStages);
  saveCurrentRouteView();
 });
let routeSavePending=false;
function scheduleRouteViewSave(){
 if(routeSavePending||routeIndex<0)return;
 routeSavePending=true;
 requestAnimationFrame(()=>{routeSavePending=false;saveCurrentRouteView();});
}
for(const stage of document.querySelectorAll('[data-layout-stage]'))
 stage.addEventListener('scroll',scheduleRouteViewSave,{passive:true});
window.addEventListener('scroll',()=>{scheduleRouteViewSave();},{passive:true});
if(location.hash){
 const initialAnchor=location.hash.slice(1);
 const initialTarget=document.getElementById(initialAnchor);
 const initialState=history.state?.anchor===initialAnchor?history.state:null;
 const initialProjection=initialState?.projection??(
  initialAnchor.startsWith('node-data-')||initialTarget?.matches('[data-port]')?'data':'flow');
 const initialStackValid=hasRouteHistoryState(initialState);
 routeAnchors=initialStackValid?[...initialState.routeAnchors]:[initialAnchor];
 routeProjections=initialStackValid?[...initialState.routeProjections]:[initialProjection];
 routeViews=initialStackValid?initialState.routeViews.map(view=>({...view})):[initialState??{projection:initialProjection,expanded:[],scrollX:window.scrollX,scrollY:window.scrollY}];
 routeIndex=initialStackValid?initialState.routeIndex:0;
 routeProjections[routeIndex]=initialProjection;
 routeViews[routeIndex]={
  ...routeViews[routeIndex],
  projection:initialProjection,
  expanded:initialState?.expanded??routeViews[routeIndex].expanded??[],
  scrollX:initialState?.scrollX??routeViews[routeIndex].scrollX??window.scrollX,
  scrollY:initialState?.scrollY??routeViews[routeIndex].scrollY??window.scrollY
 };
 history.replaceState(routeHistoryState(initialAnchor,routeIndex),'',location.hash);
 restoreRouteView(routeViews[routeIndex],initialAnchor);
 if(!initialState)restoreLocation(initialAnchor);
 saveCurrentRouteView();
}
updateNavigationControls();
function outlineLabel(source){
 return source.querySelector(':scope > button[data-select-node]')?.textContent.trim()||
  source.querySelector(':scope > .prose')?.textContent.trim()||
  source.querySelector(':scope > summary > .prose')?.textContent.trim()||'Graph item';
}
function addOutlineEntry(parent,source,target,address,mode='prose'){
 const item=document.createElement('li');
 const button=document.createElement('button');
 button.type='button';
 button.className='outline-target';
 button.dataset.graphMode=mode;
 button.dataset.outlineTarget=target.id;
 button.dataset.outlineAddress=address;
 button.dataset.outlineSource=target.id;
 const prose=document.createElement('span');
 prose.className='prose';
 prose.textContent=outlineLabel(source);
 const technical=document.createElement('code');
 technical.className='technical';
 technical.textContent=address;
 button.append(prose,technical);
 item.append(button);
 const children=document.createElement('ol');
 item.append(children);
 parent.append(item);
 return children;
}
function addFunctionOutline(parent,fn,projection){
 const anchor=fn.querySelector(':scope > .function-anchor');
 if(!anchor)return;
 const diagram=fn.querySelector(`.graph-diagram[data-diagram-projection="${projection}"]`);
 const mode=diagram?.dataset.graphMode??'prose';
 const entries=addOutlineEntry(parent,fn,anchor,
  fn.querySelector(':scope > summary > code.technical')?.textContent.trim()||anchor.id,mode);
 for(const node of fn.querySelectorAll(`[data-layout-projection="${projection}"][data-layout-address]`))
  addOutlineEntry(entries,node,node,node.dataset.layoutAddress,mode);
}
function addModuleOutline(list,module,projection){
 const anchor=module.querySelector(':scope > .module-anchor');
 if(!anchor)return;
 const entries=addOutlineEntry(list,module,anchor,
  module.querySelector(':scope > summary > code.technical')?.textContent.trim()||anchor.id);
 for(const fn of module.querySelectorAll(':scope > details.function'))
  addFunctionOutline(entries,fn,projection);
}
function renderTextOutline(){
 const list=document.getElementById('graph-outline-list');
 const disclosure=list.closest('details');
 const wasOpen=disclosure.open;
 list.replaceChildren();
 for(const module of document.querySelectorAll('details.module'))
  addModuleOutline(list,module,document.body.dataset.projection);
 disclosure.open=wasOpen;
 syncTextOutlineSearch(document.getElementById('graph-search').value.trim().toLocaleLowerCase());
}
function syncTextOutlineSearch(query){
 for(const button of document.querySelectorAll('button[data-outline-source]')){
  const source=document.getElementById(button.dataset.outlineSource);
  const item=button.closest('li');
  item.hidden=Boolean(query&&(source?.hidden||source?.closest('details.function')?.hidden||source?.closest('details.module')?.hidden));
 }
}
const textOutline=document.getElementById('graph-outline-list');
textOutline.addEventListener('click',event=>{
 const button=event.target.closest('button[data-outline-target]');
 if(button)navigateTo(button.dataset.outlineTarget);
});
const search=document.getElementById('graph-search');
const searchStatus=document.getElementById('search-status');
document.querySelector('#graph-text-outline > details').addEventListener('toggle',saveCurrentRouteView);
renderTextOutline();
let openBeforeSearch=null;
search.addEventListener('input',()=>{
 const query=search.value.trim().toLocaleLowerCase();
 if(query&&!openBeforeSearch)
  openBeforeSearch=new Map([...document.querySelectorAll('details')].map(item=>[item,item.open]));
 if(!query&&openBeforeSearch){
  for(const [item,wasOpen] of openBeforeSearch) item.open=wasOpen;
  openBeforeSearch=null;
 }
 let visibleFunctions=0;
 for(const module of document.querySelectorAll('details.module')){
  const moduleMatch=!query||module.querySelector(':scope > summary').textContent.toLocaleLowerCase().includes(query);
  let moduleHasMatch=moduleMatch;
  for(const fn of module.querySelectorAll(':scope > details.function')){
   const functionMatch=!query||fn.querySelector(':scope > summary').textContent.toLocaleLowerCase().includes(query);
   let symbolMatch=false;
   for(const node of fn.querySelectorAll('[data-node]')){
    const text=(node.textContent+' '+node.dataset.node).toLocaleLowerCase();
    const matches=!query||text.includes(query);
    node.hidden = Boolean(query&&!moduleMatch&&!functionMatch&&!matches);
    if(matches) symbolMatch=true;
   }
   for(const port of fn.querySelectorAll('[data-port]')){
    const text=(port.textContent+' '+port.dataset.port).toLocaleLowerCase();
    const matches=!query||text.includes(query);
    port.hidden=Boolean(query&&!moduleMatch&&!functionMatch&&!matches);
    if(matches)symbolMatch=true;
   }
   const visible=!query||moduleMatch||functionMatch||symbolMatch;
   fn.hidden=!visible;
   if(visible){moduleHasMatch=true;visibleFunctions++;if(query)fn.open=true;}
  }
  module.hidden=Boolean(query&&!moduleHasMatch);
  if(query&&moduleHasMatch) module.open=true;
 }
 searchStatus.textContent=query?`${visibleFunctions} matching function(s)`:'';
 syncTextOutlineSearch(query);
});
</script></body></html>"#,
    );
    html
}
