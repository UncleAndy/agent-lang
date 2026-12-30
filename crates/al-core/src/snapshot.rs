use crate::{ContractKind, Signature, SourceSpan};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FunctionAddress {
    pub module_path: String,
    pub function: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeAddress {
    pub function: FunctionAddress,
    pub node_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TypeAddress {
    pub module_path: String,
    pub type_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeclarationAddress {
    Function(FunctionAddress),
    External(FunctionAddress),
    Type(TypeAddress),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PortOwner {
    Function(FunctionAddress),
    Node(NodeAddress),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PortKind {
    Parameter(usize),
    Input(usize),
    Output,
    Return,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PortAddress {
    pub owner: PortOwner,
    pub kind: PortKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedPort {
    pub address: PortAddress,
    pub type_name: Option<String>,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSnapshot {
    pub address: FunctionAddress,
    pub signature: Signature,
    pub external: bool,
    pub body_span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSnapshot {
    pub address: NodeAddress,
    pub callee: String,
    pub result_type: Option<String>,
    pub source_id: Option<String>,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnapshotEdgeKind {
    Data,
    Completion,
    ReturnBarrier,
    Invocation,
    Callback,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SnapshotEdge {
    pub function: FunctionAddress,
    pub from: String,
    pub to: String,
    pub kind: SnapshotEdgeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CallbackSlot {
    pub call_site: NodeAddress,
    pub index: usize,
    pub target: String,
    pub parameter_types: Vec<String>,
    pub return_type: String,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnSelector {
    pub function: FunctionAddress,
    pub expression: String,
    pub references: Vec<String>,
    pub calls: Vec<NodeAddress>,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContractReference {
    pub owner: FunctionAddress,
    pub kind: ContractKind,
    pub path: String,
    pub source_span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExecutionDomain {
    Compute,
    Relational,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegionAddress {
    pub function: FunctionAddress,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionRegion {
    pub address: RegionAddress,
    pub domain: ExecutionDomain,
    pub domain_constraints: BTreeSet<ExecutionDomain>,
    pub source_ids: BTreeSet<NodeAddress>,
    pub plan_types: BTreeMap<NodeAddress, String>,
    pub transitive_effects: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallSiteSlot {
    Operation,
    Callback(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CallSiteSpecialization {
    pub call_site: NodeAddress,
    pub slot: CallSiteSlot,
    pub callee: String,
    pub domain: ExecutionDomain,
    pub target_region: Option<RegionAddress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    MaterializedRows,
    ScalarResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferPoint {
    pub source: NodeAddress,
    pub from: RegionAddress,
    pub to: RegionAddress,
    pub value_type: String,
    pub kind: TransferKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecutionPlan {
    pub regions: BTreeMap<RegionAddress, ExecutionRegion>,
    pub call_sites: BTreeSet<CallSiteSpecialization>,
    pub transfer_points: Vec<TransferPoint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSnapshot {
    pub language: String,
    pub entry: Option<String>,
    pub revision: String,
    pub module_revisions: BTreeMap<String, String>,
    pub module_index: BTreeMap<String, PathBuf>,
    pub symbol_index: BTreeMap<String, DeclarationAddress>,
    pub declarations: BTreeMap<DeclarationAddress, SourceSpan>,
    pub functions: BTreeMap<FunctionAddress, FunctionSnapshot>,
    pub nodes: BTreeMap<NodeAddress, NodeSnapshot>,
    pub ports: BTreeMap<PortAddress, TypedPort>,
    pub edges: BTreeSet<SnapshotEdge>,
    pub callback_slots: BTreeSet<CallbackSlot>,
    pub return_selectors: BTreeMap<FunctionAddress, ReturnSelector>,
    pub contract_references: BTreeSet<ContractReference>,
    pub reverse_dependencies: BTreeMap<DeclarationAddress, BTreeSet<DeclarationAddress>>,
    pub execution: ExecutionPlan,
}
