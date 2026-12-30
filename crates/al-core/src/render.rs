use crate::{
    ContractKind, Error, ExternalBehavior, ExternalReplay, ExternalStability, Module, Signature,
};

pub fn render_module(module: &Module) -> Result<String, Error> {
    let mut output = format!("agentlang 0.1;\nmodule {};\n\n", module.name);
    render_types(module, &mut output);
    for signature in &module.external {
        render_external(module, signature, &mut output)?;
    }
    for signature in &module.functions {
        render_function(module, signature, &mut output)?;
    }
    Ok(output)
}

fn render_types(module: &Module, output: &mut String) {
    for name in &module.declared_types {
        if let Some(fields) = module.records.get(name) {
            let fields = fields
                .iter()
                .map(|(field, ty)| format!("{field}: {ty}"))
                .collect::<Vec<_>>()
                .join(", ");
            output.push_str(&format!("record {name} {{ {fields} }}\n\n"));
        } else if let Some(tags) = module.enums.get(name) {
            output.push_str(&format!(
                "enum {name} {{ {} }}\n\n",
                tags.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        } else if module.opaque_types.contains(name) {
            output.push_str(&format!("opaque {name};\n\n"));
        }
    }
}

fn render_external(
    module: &Module,
    signature: &Signature,
    output: &mut String,
) -> Result<(), Error> {
    let behavior = signature.behavior.as_ref().ok_or_else(|| {
        Error::Semantic(format!(
            "external behavior missing for {}::{}",
            module.name, signature.name
        ))
    })?;
    let signature_text = render_signature(signature)?;
    let behavior_text = render_behavior(behavior);
    let contracts = module
        .contracts
        .iter()
        .filter(|clause| clause.owner == signature.name)
        .collect::<Vec<_>>();
    output.push_str(&format!("external {signature_text} {behavior_text}"));
    if contracts.is_empty() {
        output.push_str(";\n\n");
    } else {
        output.push_str(" {\n");
        render_contracts(&contracts, output);
        output.push_str("}\n\n");
    }
    Ok(())
}

fn render_function(
    module: &Module,
    signature: &Signature,
    output: &mut String,
) -> Result<(), Error> {
    let body = module
        .bodies
        .iter()
        .find(|body| body.function == signature.name)
        .ok_or_else(|| {
            Error::Semantic(format!(
                "function body missing for {}::{}",
                module.name, signature.name
            ))
        })?;
    output.push_str(&format!("fn {}", render_signature(signature)?));
    let contracts = module
        .contracts
        .iter()
        .filter(|clause| clause.owner == signature.name)
        .collect::<Vec<_>>();
    for contract in contracts {
        output.push_str(&format!(
            "\n    {} {};",
            contract_name(&contract.kind),
            contract.expression
        ));
    }
    output.push_str(" {\n");
    for node in &body.nodes {
        output.push_str(&format!(
            "    @{}: {} = {}({})",
            node.id,
            node.result_type,
            node.callee,
            node.argument_values.join(", ")
        ));
        if !node.after.is_empty() {
            output.push_str(" after ");
            output.push_str(
                &node
                    .after
                    .iter()
                    .map(|predecessor| format!("@{predecessor}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        output.push_str(";\n");
    }
    output.push_str(&format!("    return {};\n}}\n\n", body.return_expression));
    Ok(())
}

fn render_signature(signature: &Signature) -> Result<String, Error> {
    if signature.args.len() != signature.arg_types.len() {
        return Err(Error::Semantic(format!(
            "parameter names and types do not match for {}",
            signature.name
        )));
    }
    let parameters = signature
        .args
        .iter()
        .zip(&signature.arg_types)
        .map(|(name, ty)| format!("{name}: {ty}"))
        .collect::<Vec<_>>()
        .join(", ");
    let effects = if signature.pure {
        "!pure".to_owned()
    } else {
        format!("!{{{}}}", signature.effects.join(", "))
    };
    Ok(format!(
        "{}({parameters}) -> {} {effects}",
        signature.name, signature.returns
    ))
}

fn render_behavior(behavior: &ExternalBehavior) -> String {
    let stability = match behavior.stability {
        ExternalStability::Stable => "stable",
        ExternalStability::Variable => "variable",
    };
    let replay = match behavior.replay {
        ExternalReplay::Once => "once",
        ExternalReplay::Idempotent => "idempotent",
    };
    format!("{stability} {replay}")
}

fn render_contracts(contracts: &[&crate::ContractClause], output: &mut String) {
    for contract in contracts {
        output.push_str(&format!(
            "    {} {};\n",
            contract_name(&contract.kind),
            contract.expression
        ));
    }
}

fn contract_name(kind: &ContractKind) -> &'static str {
    match kind {
        ContractKind::Requires => "requires",
        ContractKind::Ensures => "ensures",
    }
}
