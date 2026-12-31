use al_core::{
    FunctionAddress, FunctionBody, GraphNode, Module, PortAddress, PortKind, PortOwner, Project,
    ProjectSnapshot, SnapshotEdgeKind, project_semantic_revision,
};
use al_hum::Note;
use std::collections::{BTreeMap, HashSet};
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

fn label(context: &RenderContext<'_>, module: &str, target: &str) -> String {
    let Some(note) = explanation(context.notes, module, target) else {
        return "Description unavailable".to_owned();
    };
    format!(
        "{}{}",
        escaped(&note.title),
        context.verification_badge(note)
    )
}

fn rationale(context: &RenderContext<'_>, module: &str, target: &str) -> String {
    explanation(context.notes, module, target).map_or_else(
        || "No current explanation is available.".to_owned(),
        |note| escaped(&note.why),
    )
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
    let position = layout.position_or_default(projection, address, index);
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
        let node_label = label(context, &module.name, &target);
        let node_why = rationale(context, &module.name, &target);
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
        let _ = write!(
            html,
            "<li class=\"node graph-node\" id=\"{}\" data-node=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph block\" title=\"Drag or use arrow keys to move\">↕</button><button class=\"node-select\" type=\"button\" data-select-node=\"{}\" data-selection-rationale=\"{}\"{} aria-controls=\"graph-inspector\">{node_label}</button>\
            <small class=\"prose\">{node_why}</small><code class=\"technical\">@{}: {} = {}({})</code></li>",
            escaped(&node_dom_id(&module.name, &body.function, &node.id)),
            escaped(&address),
            escaped(&address),
            escaped(&node_why),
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
        "<svg class=\"graph-links\" data-graph-projection=\"{projection}\" role=\"img\" aria-label=\"Graph connections\"><defs><marker id=\"{marker}\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto-start-reverse\"><path d=\"M 0 0 L 10 5 L 0 10 z\"></path></marker></defs>"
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
        "<li class=\"graph-node graph-inputs\" data-node=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph input\" title=\"Drag or use arrow keys to move\">↕</button><strong>Входные данные</strong><small>{}</small></li>",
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
        "<li class=\"return-barrier graph-node\" data-edge-kind=\"return-barrier\" data-function=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph block\" title=\"Drag or use arrow keys to move\">↕</button><span class=\"prose\">Function return</span><code class=\"technical\">return {}</code></li>",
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
        let _ = write!(
            html,
            "<details class=\"function\" data-scope-anchor=\"{}\"><summary><span class=\"prose\">{}</span><small class=\"prose\">{}</small>\
            <code class=\"technical\">{}::{}</code></summary>\
            <p class=\"technical\">({:?}) → {} effects={:?}</p>",
            escaped(&function_dom_id(&module.name, name)),
            label(context, &module.name, name),
            rationale(context, &module.name, name),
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
            html.push_str(
                "<p class=\"technical provider-status\">Provider binding is not present in the graph snapshot.</p>",
            );
        }
        let address = FunctionAddress {
            module_path: module.name.clone(),
            function: name.clone(),
        };
        if let Some(body) = module.bodies.iter().find(|body| body.function == *name) {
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
            html.push_str("</ol></div><div class=\"data\"><p>Потоки данных и зависимости</p><div class=\"graph-viewport\" data-layout-stage=\"data\" role=\"region\" aria-label=\"Dataflow graph\"><ol class=\"data-stage\">");
            graph_edges_html(html, snapshot, &address, "data");
            input_node_html(html, module, name, signature, context.layout, "data");
            for (index, node) in ordered_nodes(body).into_iter().enumerate() {
                let node_address = format!("{}::{name}::{}", module.name, node.id);
                let placement =
                    layout_attributes(context.layout, "data", &node_address, index + index_offset);
                let node_label = label(context, &module.name, &format!("{name}/@{}", node.id));
                let node_why = rationale(context, &module.name, &format!("{name}/@{}", node.id));
                let drill_target = resolve_function_target(project, &module.name, &node.callee)
                    .map(|target| {
                        format!(
                            " data-drill-target=\"{}\"",
                            escaped(&function_dom_id(&target.module_path, &target.function))
                        )
                    })
                    .unwrap_or_default();
                let _ = write!(
                    html,
                    "<li class=\"graph-node\" id=\"{}\" data-node=\"{}\"{placement}><button class=\"node-move\" type=\"button\" data-layout-handle aria-label=\"Move graph block\" title=\"Drag or use arrow keys to move\">↕</button><button class=\"node-select\" type=\"button\" data-select-node=\"{}\" data-selection-rationale=\"{}\"{} aria-controls=\"graph-inspector\">{}</button><span class=\"technical\"> — inputs: {}; after: {}</span></li>",
                    escaped(&data_node_dom_id(&module.name, name, &node.id)),
                    escaped(&node_address),
                    escaped(&node_address),
                    escaped(&node_why),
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
            edges_html(html, snapshot, &address);
            execution_details_html(html, snapshot, &address);
            html.push_str("</div>");
        }
        callback_slots_html(html, snapshot, &address);
        function_ports_html(html, snapshot, &address);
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
summary{cursor:pointer;font-size:1.15rem;font-weight:650}.function{margin-left:1rem;background:#1e2e41}.node{padding:.7rem;margin:.5rem 0;background:#24344a;border-left:3px solid #8fdcd7;border-radius:.3rem}.graph-viewport{max-width:100%;overflow:auto;border:1px solid #42516a;border-radius:.4rem;margin:.6rem 0}.graph-viewport > ol{box-sizing:border-box;position:relative;min-width:840px;min-height:240px;list-style:none;margin:0;padding:0;transform:scale(var(--graph-zoom,1));transform-origin:top left}.graph-viewport > ol > .graph-node,.graph-viewport > ol > li[data-layout-address]{position:absolute;z-index:1;box-sizing:border-box;left:var(--node-x);top:var(--node-y);width:220px;margin:0;padding:.7rem;background:#24344a;border:1px solid #62748e;border-left:3px solid #8fdcd7;border-radius:.4rem}.graph-links{position:absolute;z-index:0;inset:0;width:100%;height:100%;overflow:visible;pointer-events:none}.graph-links marker path{fill:#dce7f4}.graph-edge{fill:none;stroke:#69cfc2;stroke-width:2.5}.graph-edge-completion{stroke:#f4bd54;stroke-dasharray:8 6}.graph-edge-return-barrier{stroke:#98a7bd;stroke-dasharray:3 6}.graph-inputs{border-left-color:#90b8ff!important}.graph-inputs strong{display:block}.graph-legend{margin:.4rem 0;color:#c2cede;font-size:.95rem}#graph-inspector{border:1px solid #62748e;border-radius:.6rem;padding:.7rem 1rem;margin:.8rem 0;background:#182438}#graph-inspector h2{font-size:1rem;margin:.1rem 0 .4rem}
small{display:block;color:#b7c2d2}.unverified{font-size:.7em;color:#ffd08a;margin-left:.5em}.stale{font-size:.7em;color:#ff9a9a;margin-left:.5em}.technical{display:none;color:#9ed7ee;white-space:pre-wrap;overflow-wrap:anywhere}
body[data-mode="details"] .technical{display:block}body[data-projection="flow"] .data,body[data-projection="data"] .flow{display:none}
code{font:14px/1.5 ui-monospace,monospace}ol{padding-left:1.5rem}#graph-breadcrumbs ol{display:flex;flex-wrap:wrap;gap:.4rem;list-style:none;padding:0;margin:0}#graph-breadcrumbs button{padding:.25rem .5rem}[hidden]{display:none!important}
</style></head><body data-mode="prose" data-projection="flow" data-graph-zoom="1"><header><h1>Граф AgentLang</h1><p>Откройте модуль и функцию, чтобы увидеть блок-схему. Узлы идут сверху вниз; стрелки показывают направление связи.</p></header>
<nav aria-label="Управление графом"><label class="search">Поиск <input id="graph-search" type="search" aria-label="Поиск по названию или символу"></label>
<span id="search-status" role="status" aria-live="polite"></span>
<button type="button" id="graph-up" aria-label="Up to containing scope" disabled>Up</button>
<button type="button" id="graph-back" aria-label="Back" disabled>Back</button>
<button type="button" id="graph-forward" aria-label="Forward" disabled>Forward</button>
<button type="button" data-set-mode="prose" aria-pressed="true">Только пояснения</button>
<button type="button" data-set-mode="details" aria-pressed="false">Пояснения, код и детали</button>
<button type="button" data-set-projection="flow" aria-pressed="true">Порядок выполнения</button>
<button type="button" data-set-projection="data" aria-pressed="false">Потоки данных</button>
<button type="button" id="graph-zoom-out" aria-label="Zoom out">−</button><span id="graph-zoom-value" role="status" aria-live="polite">100%</span><button type="button" id="graph-zoom-in" aria-label="Zoom in">+</button>
<span id="layout-save-status" role="status" aria-live="polite"></span>
<button type="button" id="save-presentation-layout">Сохранить расположение</button></nav>
<p class="graph-legend">Сплошная линия — зависимость данных; пунктирная линия — порядок выполнения или барьер возврата; стрелка показывает направление связи.</p>
<nav id="graph-breadcrumbs" aria-label="Navigation breadcrumb"><ol></ol></nav><nav id="graph-text-outline" aria-label="Text outline"><details><summary>Text outline</summary><ol id="graph-outline-list"></ol></details></nav><main>
<aside id="graph-inspector" aria-labelledby="inspector-heading" aria-live="polite"><h2 id="inspector-heading">Selection</h2>
<p id="inspector-title">Select a graph block.</p><p id="inspector-rationale"></p>
<pre id="inspector-technical" class="technical" hidden><code></code></pre></aside>"#,
    );
    for module in project.modules.values() {
        let _ = write!(
            html,
            "<details class=\"module\" data-scope-anchor=\"{}\"><summary><span class=\"prose\">{}</span><small class=\"prose\">{}</small>\
            <code class=\"technical\">{}</code></summary>",
            escaped(&module_dom_id(&module.name)),
            label(&context, &module.name, "module"),
            rationale(&context, &module.name, "module"),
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
function resizeGraphStages(){
 for(const viewport of document.querySelectorAll('[data-layout-stage]')){
  const stage=viewport.querySelector(':scope > ol');
  if(!stage)continue;
  let width=840,height=240;
  for(const node of stage.querySelectorAll(':scope > [data-layout-address]')){
   width=Math.max(width,Number(node.dataset.layoutX)+260);
   height=Math.max(height,Number(node.dataset.layoutY)+140);
  }
  stage.style.width=`${width}px`;
  stage.style.height=`${height}px`;
 }
 drawGraphEdges();
}
function graphEdgePath(svg,from,to){
 const zoom=Number(document.body.dataset.graphZoom??1);
 const origin=svg.getBoundingClientRect();
 const source=from.getBoundingClientRect();
 const target=to.getBoundingClientRect();
 const x1=(source.left+source.width/2-origin.left)/zoom;
 const y1=(source.top+source.height/2-origin.top)/zoom;
 const x2=(target.left+target.width/2-origin.left)/zoom;
 const y2=(target.top+target.height/2-origin.top)/zoom;
 if(Math.abs(y2-y1)>=Math.abs(x2-x1)){
  const direction=Math.sign(y2-y1)||1;
  const startY=y1+direction*source.height/zoom/2;
  const endY=y2-direction*target.height/zoom/2;
  const bend=(startY+endY)/2;
  return `M ${x1} ${startY} C ${x1} ${bend}, ${x2} ${bend}, ${x2} ${endY}`;
 }
 const direction=Math.sign(x2-x1)||1;
 const startX=x1+direction*source.width/zoom/2;
 const endX=x2-direction*target.width/zoom/2;
 const bend=(startX+endX)/2;
 return `M ${startX} ${y1} C ${bend} ${y1}, ${bend} ${y2}, ${endX} ${y2}`;
}
function drawGraphEdges(){
 for(const viewport of document.querySelectorAll('[data-layout-stage]')){
  const stage=viewport.querySelector(':scope > ol');
  const svg=stage?.querySelector(':scope > svg.graph-links');
  if(!stage||!svg)continue;
  const nodes=new Map([...stage.querySelectorAll(':scope > [data-layout-address]')]
   .map(node=>[node.dataset.layoutAddress,node]));
  for(const edge of svg.querySelectorAll('path.graph-edge')){
   const from=nodes.get(edge.dataset.from);
   const to=nodes.get(edge.dataset.to);
   edge.hidden=Boolean(!from||!to||!from.getClientRects().length||!to.getClientRects().length);
   if(!edge.hidden)edge.setAttribute('d',graphEdgePath(svg,from,to));
  }
 }
}
resizeGraphStages();
function applyGraphZoom(value){
 const zoom=Math.max(0.5,Math.min(2,Math.round(value*100)/100));
 document.body.dataset.graphZoom=String(zoom);
 document.documentElement.style.setProperty('--graph-zoom',String(zoom));
 document.getElementById('graph-zoom-value').textContent=`${Math.round(zoom*100)}%`;
 drawGraphEdges();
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
 for(const projection of ['flow','data']){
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
  setGraphNodePosition(handle.closest('[data-layout-address]'),
   drag.nodeX+event.clientX-drag.startX,drag.nodeY+event.clientY-drag.startY);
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
for(const button of document.querySelectorAll('button[data-set-mode],button[data-set-projection]')){
 button.addEventListener('click',()=>{
  const group=button.hasAttribute('data-set-mode')?'mode':'projection';
  document.body.dataset[group]=button.dataset[group==='mode'?'setMode':'setProjection'];
  for(const peer of document.querySelectorAll('button[data-set-'+group+']'))
   peer.setAttribute('aria-pressed',String(peer===button));
  if(group==='mode') updateInspector();
  else { drawGraphEdges(); saveCurrentRouteView(); renderTextOutline(); }
 });
}
const upButton=document.getElementById('graph-up');
const backButton=document.getElementById('graph-back');
const forwardButton=document.getElementById('graph-forward');
const breadcrumbs=document.querySelector('#graph-breadcrumbs ol');
history.scrollRestoration='manual';
function graphStageKey(stage){
 const anchor=stage.closest('details.function')?.querySelector(':scope > .function-anchor')?.id??'unknown';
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
let selectedButton=null;
let selectedScope=null;
let selectedPort=null;
let staleAnchor=null;
function updateInspector(){
 const hasSelection=Boolean(selectedButton||selectedScope||selectedPort||staleAnchor);
 inspectorTechnical.hidden=!hasSelection||document.body.dataset.mode!=='details';
 if(staleAnchor){
  inspectorTitle.textContent='Stale graph location';
  inspectorRationale.textContent='This location is no longer present in the current graph.';
  inspectorCode.textContent=staleAnchor;
  return;
 }
 if(selectedButton){
  const node=selectedButton.closest('[data-node]');
  inspectorTitle.textContent=selectedButton.textContent.trim();
  inspectorRationale.textContent=selectedButton.dataset.selectionRationale||'No current explanation is available.';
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
 button.addEventListener('click',()=>selectNode(button));
 button.addEventListener('keydown',event=>{
  if(event.key==='Enter'&&button.dataset.drillTarget){event.preventDefault();drillNode(button);}
 });
 button.addEventListener('dblclick',()=>drillNode(button));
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
function addOutlineEntry(parent,source,target,address){
 const item=document.createElement('li');
 const button=document.createElement('button');
 button.type='button';
 button.className='outline-target';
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
 const entries=addOutlineEntry(parent,fn,anchor,
  fn.querySelector(':scope > summary > code.technical')?.textContent.trim()||anchor.id);
 for(const node of fn.querySelectorAll(`[data-layout-projection="${projection}"][data-layout-address]`))
  addOutlineEntry(entries,node,node,node.dataset.layoutAddress);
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
 syncTextOutlineSearch(search.value.trim().toLocaleLowerCase());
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
