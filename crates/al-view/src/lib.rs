use al_core::{
    FunctionAddress, FunctionBody, GraphNode, Module, PortAddress, PortKind, PortOwner, Project,
    ProjectSnapshot, SnapshotEdgeKind, project_semantic_revision,
};
use al_hum::Note;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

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

fn node_html(
    html: &mut String,
    project: &Project,
    module: &Module,
    body: &FunctionBody,
    context: &RenderContext<'_>,
) {
    for node in ordered_nodes(body) {
        let target = format!("{}/@{}", body.function, node.id);
        let node_label = label(context, &module.name, &target);
        let node_why = rationale(context, &module.name, &target);
        let address = format!("{}::{}::{}", module.name, body.function, node.id);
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
            "<li class=\"node\" id=\"{}\" data-node=\"{}\"><button class=\"node-select\" type=\"button\" data-select-node=\"{}\" data-selection-rationale=\"{}\"{} aria-controls=\"graph-inspector\">{node_label}</button>\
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

fn return_barrier_html(html: &mut String, snapshot: &ProjectSnapshot, function: &FunctionAddress) {
    let Some(selector) = snapshot.return_selectors.get(function) else {
        return;
    };
    let address = format!("{}::{}", function.module_path, function.function);
    let _ = write!(
        html,
        "<li class=\"return-barrier\" data-edge-kind=\"return-barrier\" data-function=\"{}\"><span class=\"prose\">Function return</span><code class=\"technical\">return {}</code></li>",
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
            html.push_str("<ol class=\"flow\">");
            node_html(html, project, module, body, context);
            return_barrier_html(html, snapshot, &address);
            html.push_str("</ol><div class=\"data\"><p>Values and dependencies</p><ol>");
            for node in ordered_nodes(body) {
                let node_address = format!("{}::{name}::{}", module.name, node.id);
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
                    "<li id=\"{}\" data-node=\"{}\"><button class=\"node-select\" type=\"button\" data-select-node=\"{}\" data-selection-rationale=\"{}\"{} aria-controls=\"graph-inspector\">{}</button><span class=\"technical\"> — inputs: {}; after: {}</span></li>",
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
            html.push_str("</ol>");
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
    let context = RenderContext {
        notes,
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
<meta name="viewport" content="width=device-width, initial-scale=1"><title>AgentLang graph</title>
<style>
:root{color-scheme:dark;font:16px/1.5 system-ui,sans-serif;background:#101722;color:#e9edf5}
body{max-width:1080px;margin:auto;padding:2rem}h1{margin:0 0 .3rem}header p{color:#aeb8c8}
nav{display:flex;gap:.6rem;flex-wrap:wrap;margin:1.5rem 0}button{background:#273449;color:inherit;border:1px solid #62748e;border-radius:.5rem;padding:.55rem .9rem;cursor:pointer}
button[aria-pressed=true]{border-color:#8fdcd7;background:#22545c}button.node-select{display:block;text-align:left;font:inherit;background:transparent;border:0;padding:0;color:inherit}button.node-select:focus-visible{outline:2px solid #8fdcd7;outline-offset:3px}label.search{display:flex;align-items:center;gap:.5rem}input[type=search]{background:#101722;color:inherit;border:1px solid #62748e;border-radius:.4rem;padding:.55rem}details{border:1px solid #42516a;border-radius:.65rem;margin:.8rem 0;padding:.8rem 1rem;background:#182438}
summary{cursor:pointer;font-size:1.15rem;font-weight:650}.function{margin-left:1rem;background:#1e2e41}.node{padding:.7rem;margin:.5rem 0;background:#24344a;border-left:3px solid #8fdcd7;border-radius:.3rem}#graph-inspector{border:1px solid #62748e;border-radius:.6rem;padding:.7rem 1rem;margin:.8rem 0;background:#182438}#graph-inspector h2{font-size:1rem;margin:.1rem 0 .4rem}
small{display:block;color:#b7c2d2}.unverified{font-size:.7em;color:#ffd08a;margin-left:.5em}.stale{font-size:.7em;color:#ff9a9a;margin-left:.5em}.technical{display:none;color:#9ed7ee;white-space:pre-wrap;overflow-wrap:anywhere}
body[data-mode="details"] .technical{display:block}body[data-projection="flow"] .data,body[data-projection="data"] .flow{display:none}
code{font:14px/1.5 ui-monospace,monospace}ol{padding-left:1.5rem}#graph-breadcrumbs ol{display:flex;flex-wrap:wrap;gap:.4rem;list-style:none;padding:0;margin:0}#graph-breadcrumbs button{padding:.25rem .5rem}[hidden]{display:none!important}
</style></head><body data-mode="prose" data-projection="flow"><header><h1>AgentLang</h1><p>Project overview · choose a module to explore</p></header>
<nav aria-label="Graph controls"><label class="search">Search <input id="graph-search" type="search" aria-label="Search by title or symbol"></label>
<span id="search-status" role="status" aria-live="polite"></span>
<button type="button" id="graph-up" aria-label="Up to containing scope" disabled>Up</button>
<button type="button" id="graph-back" aria-label="Back" disabled>Back</button>
<button type="button" id="graph-forward" aria-label="Forward" disabled>Forward</button>
<button type="button" data-set-mode="prose" aria-pressed="true">Explanations only</button>
<button type="button" data-set-mode="details" aria-pressed="false">Explanations + code and details</button>
<button type="button" data-set-projection="flow" aria-pressed="true">Flow</button>
<button type="button" data-set-projection="data" aria-pressed="false">Data</button></nav>
<nav id="graph-breadcrumbs" aria-label="Navigation breadcrumb"><ol></ol></nav><main>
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
    html.push_str(
        r#"</main><script>
for(const button of document.querySelectorAll('button[data-set-mode],button[data-set-projection]')){
 button.addEventListener('click',()=>{
  const group=button.hasAttribute('data-set-mode')?'mode':'projection';
  document.body.dataset[group]=button.dataset[group==='mode'?'setMode':'setProjection'];
  for(const peer of document.querySelectorAll('button[data-set-'+group+']'))
   peer.setAttribute('aria-pressed',String(peer===button));
  if(group==='mode') updateInspector();
  else saveCurrentRouteView();
 });
}
const upButton=document.getElementById('graph-up');
const backButton=document.getElementById('graph-back');
const forwardButton=document.getElementById('graph-forward');
const breadcrumbs=document.querySelector('#graph-breadcrumbs ol');
history.scrollRestoration='manual';
let routeAnchors=[];
let routeProjections=[];
let routeViews=[];
let routeIndex=-1;
function captureRouteView(){
 return {
  projection:document.body.dataset.projection,
  expanded:[...document.querySelectorAll('details[open][data-scope-anchor]')].map(scope=>scope.dataset.scopeAnchor),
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
 restoreLocation(anchor,false);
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
 scope.addEventListener('toggle',saveCurrentRouteView);
let routeSavePending=false;
window.addEventListener('scroll',()=>{
 if(routeSavePending||routeIndex<0)return;
 routeSavePending=true;
 requestAnimationFrame(()=>{routeSavePending=false;saveCurrentRouteView();});
},{passive:true});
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
const search=document.getElementById('graph-search');
const searchStatus=document.getElementById('search-status');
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
});
</script></body></html>"#,
    );
    html
}
