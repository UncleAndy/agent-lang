use al_core::{
    CallSiteSlot, ContractKind, ExecutionDomain, FunctionAddress, NodeAddress, ProjectSnapshot,
    RegionAddress,
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn protected_changes(
    base: &ProjectSnapshot,
    candidate: &ProjectSnapshot,
    notes_changed: bool,
) -> Vec<String> {
    let mut changes = BTreeSet::new();
    insert_if_changed(
        &mut changes,
        contract_facts(base) != contract_facts(candidate),
        "contracts",
    );
    insert_if_changed(
        &mut changes,
        effect_facts(base) != effect_facts(candidate),
        "effects",
    );
    let domains_changed = domain_facts(base) != domain_facts(candidate)
        || base.execution.transfer_points != candidate.execution.transfer_points;
    insert_if_changed(&mut changes, domains_changed, "domains");
    insert_if_changed(&mut changes, notes_changed, "notes");
    changes.into_iter().map(str::to_owned).collect()
}

fn insert_if_changed(changes: &mut BTreeSet<&'static str>, changed: bool, category: &'static str) {
    if changed {
        changes.insert(category);
    }
}

fn contract_facts(snapshot: &ProjectSnapshot) -> BTreeSet<(FunctionAddress, ContractKind, String)> {
    snapshot
        .contract_references
        .iter()
        .map(|reference| {
            (
                reference.owner.clone(),
                reference.kind.clone(),
                reference.path.clone(),
            )
        })
        .collect()
}

fn effect_facts(snapshot: &ProjectSnapshot) -> BTreeMap<FunctionAddress, (bool, BTreeSet<String>)> {
    let mut facts = BTreeMap::new();
    for function in snapshot.functions.values() {
        facts.insert(
            function.address.clone(),
            (
                function.signature.pure,
                function.signature.effects.iter().cloned().collect(),
            ),
        );
    }
    for region in snapshot.execution.regions.values() {
        facts
            .entry(region.address.function.clone())
            .or_insert_with(|| (false, BTreeSet::new()))
            .1
            .extend(region.transitive_effects.iter().cloned());
    }
    facts
}

type RegionDomainFacts = BTreeMap<RegionAddress, (ExecutionDomain, BTreeSet<ExecutionDomain>)>;
type CallSiteDomainFacts = BTreeSet<(
    NodeAddress,
    CallSiteSlot,
    ExecutionDomain,
    Option<ExecutionDomain>,
)>;

fn domain_facts(snapshot: &ProjectSnapshot) -> (RegionDomainFacts, CallSiteDomainFacts) {
    (
        region_domain_facts(snapshot),
        call_site_domain_facts(snapshot),
    )
}

fn region_domain_facts(snapshot: &ProjectSnapshot) -> RegionDomainFacts {
    snapshot
        .execution
        .regions
        .iter()
        .map(|(address, region)| {
            (
                address.clone(),
                (region.domain, region.domain_constraints.clone()),
            )
        })
        .collect()
}

fn target_domain(
    snapshot: &ProjectSnapshot,
    target: Option<&RegionAddress>,
) -> Option<ExecutionDomain> {
    target.and_then(|address| {
        snapshot
            .execution
            .regions
            .get(address)
            .map(|region| region.domain)
    })
}

fn call_site_domain_facts(snapshot: &ProjectSnapshot) -> CallSiteDomainFacts {
    snapshot
        .execution
        .call_sites
        .iter()
        .map(|site| {
            (
                site.call_site.clone(),
                site.slot.clone(),
                site.domain,
                target_domain(snapshot, site.target_region.as_ref()),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::protected_changes;
    use al_core::{ProjectSnapshot, load_project, project_snapshot};
    use std::path::Path;

    fn split_alerts_snapshot() -> ProjectSnapshot {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
        let project = load_project(&root).unwrap();
        project_snapshot(&project).unwrap()
    }

    #[test]
    fn call_site_domain_changes_are_protected() {
        let base = split_alerts_snapshot();
        let mut candidate = base.clone();
        let mut call_site = candidate
            .execution
            .call_sites
            .iter()
            .next()
            .unwrap()
            .clone();
        candidate.execution.call_sites.remove(&call_site);
        call_site.domain = match call_site.domain {
            al_core::ExecutionDomain::Compute => al_core::ExecutionDomain::Relational,
            al_core::ExecutionDomain::Relational => al_core::ExecutionDomain::Compute,
        };
        candidate.execution.call_sites.insert(call_site);

        assert_eq!(protected_changes(&base, &candidate, false), vec!["domains"]);
    }

    #[test]
    fn source_span_only_contract_movement_is_not_protected() {
        let base = split_alerts_snapshot();
        let mut candidate = base.clone();
        let mut reference = candidate.contract_references.iter().next().unwrap().clone();
        candidate.contract_references.remove(&reference);
        reference.source_span.line_start += 1;
        candidate.contract_references.insert(reference);

        assert!(protected_changes(&base, &candidate, false).is_empty());
    }

    #[test]
    fn semantic_contract_reference_changes_are_protected() {
        let base = split_alerts_snapshot();
        let mut candidate = base.clone();
        let mut reference = candidate.contract_references.iter().next().unwrap().clone();
        candidate.contract_references.remove(&reference);
        reference.path.push_str("::changed");
        candidate.contract_references.insert(reference);

        assert_eq!(
            protected_changes(&base, &candidate, false),
            vec!["contracts"]
        );
    }

    #[test]
    fn declared_purity_change_is_a_protected_effect_change() {
        let base = split_alerts_snapshot();
        let mut candidate = base.clone();
        let predicate = candidate
            .functions
            .values_mut()
            .find(|function| function.address.module_path == "filters")
            .unwrap();
        predicate.signature.pure = !predicate.signature.pure;

        assert_eq!(protected_changes(&base, &candidate, false), vec!["effects"]);
    }
}
