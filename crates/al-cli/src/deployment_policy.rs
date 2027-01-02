use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeploymentPolicy {
    effect_grants: BTreeSet<String>,
    provider_grants: BTreeSet<String>,
}

impl DeploymentPolicy {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|error| {
            format!("cannot read deployment policy {}: {error}", path.display())
        })?;
        Self::parse(&bytes)
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let document: serde_json::Value = serde_json::from_slice(bytes)
            .map_err(|error| format!("invalid deployment policy JSON: {error}"))?;
        validate_policy_document(&document)?;
        Ok(Self {
            effect_grants: parse_effect_grants(&document["grants"])?,
            provider_grants: parse_provider_grants(&document["provider_grants"])?,
        })
    }

    pub fn missing_required_grants(&self, required: &BTreeSet<String>) -> Vec<String> {
        required.difference(&self.effect_grants).cloned().collect()
    }

    pub fn missing_required_provider_grants(&self, required: &BTreeSet<String>) -> Vec<String> {
        required
            .difference(&self.provider_grants)
            .cloned()
            .collect()
    }

    pub fn canonical_json(&self) -> String {
        serde_json::to_string_pretty(&serde_json::json!({
            "schema": 1,
            "grants": self.grant_values(),
            "provider_grants": self.provider_grant_values(),
        }))
        .expect("deployment policy JSON is serializable")
    }

    pub fn grant_values(&self) -> Vec<serde_json::Value> {
        self.effect_grants
            .iter()
            .map(|grant| {
                let (mode, resource) = split_grant(grant).expect("validated deployment grant");
                serde_json::json!({ "mode": mode, "resource": resource })
            })
            .collect()
    }

    pub fn provider_grant_values(&self) -> Vec<serde_json::Value> {
        self.provider_grants
            .iter()
            .map(|grant| {
                let (provider_id, capability) =
                    split_provider_grant(grant).expect("validated provider grant");
                serde_json::json!({ "provider_id": provider_id, "capability": capability })
            })
            .collect()
    }
}

fn validate_policy_document(document: &serde_json::Value) -> Result<(), String> {
    let fields = document
        .as_object()
        .ok_or_else(|| "deployment policy must be a JSON object".to_string())?;
    if fields.len() != 3
        || !fields.contains_key("schema")
        || !fields.contains_key("grants")
        || !fields.contains_key("provider_grants")
    {
        return Err(
            "deployment policy must contain only schema, grants and provider_grants".to_string(),
        );
    }
    if document["schema"].as_u64() != Some(1) {
        return Err("unsupported deployment policy schema".to_string());
    }
    Ok(())
}

fn parse_effect_grants(value: &serde_json::Value) -> Result<BTreeSet<String>, String> {
    let entries = value
        .as_array()
        .ok_or_else(|| "deployment policy grants must be an array".to_string())?;
    let mut grants = BTreeSet::new();
    for entry in entries {
        let grant = parse_effect_grant(entry)?;
        if !grants.insert(grant.clone()) {
            return Err(format!("duplicate deployment grant {grant}"));
        }
    }
    Ok(grants)
}

fn parse_effect_grant(value: &serde_json::Value) -> Result<String, String> {
    let fields = value
        .as_object()
        .ok_or_else(|| "each deployment grant must be an object".to_string())?;
    if fields.len() != 2 || !fields.contains_key("mode") || !fields.contains_key("resource") {
        return Err("each deployment grant must contain only mode and resource".to_string());
    }
    let mode = fields["mode"]
        .as_str()
        .ok_or_else(|| "deployment grant mode must be a string".to_string())?;
    let resource = fields["resource"]
        .as_str()
        .ok_or_else(|| "deployment grant resource must be a string".to_string())?;
    validate_effect_grant(mode, resource)?;
    Ok(format!("{mode}({resource})"))
}

fn validate_effect_grant(mode: &str, resource: &str) -> Result<(), String> {
    if !matches!(mode, "read" | "write" | "observe") {
        return Err(format!("unsupported deployment grant mode {mode:?}"));
    }
    if !fully_qualified_resource_is_valid(resource) {
        return Err(format!(
            "deployment grant resource {resource:?} must be a qualified AgentLang path"
        ));
    }
    Ok(())
}

fn parse_provider_grants(value: &serde_json::Value) -> Result<BTreeSet<String>, String> {
    let entries = value
        .as_array()
        .ok_or_else(|| "deployment policy provider_grants must be an array".to_string())?;
    let mut grants = BTreeSet::new();
    for entry in entries {
        let grant = parse_provider_grant(entry)?;
        if !grants.insert(grant.clone()) {
            return Err(format!("duplicate deployment provider grant {grant}"));
        }
    }
    Ok(grants)
}

fn parse_provider_grant(value: &serde_json::Value) -> Result<String, String> {
    validate_provider_grant_shape(value)?;
    let provider_id = provider_grant_string(value, "provider_id")?;
    let capability = provider_grant_string(value, "capability")?;
    validate_provider_grant(&provider_id, &capability)?;
    Ok(format!("{provider_id}::{capability}"))
}

fn validate_provider_grant_shape(value: &serde_json::Value) -> Result<(), String> {
    let fields = value
        .as_object()
        .ok_or_else(|| "each deployment provider grant must be an object".to_string())?;
    if fields.len() != 2
        || !fields.contains_key("provider_id")
        || !fields.contains_key("capability")
    {
        return Err(
            "each deployment provider grant must contain only provider_id and capability"
                .to_string(),
        );
    }
    Ok(())
}

fn provider_grant_string(value: &serde_json::Value, field: &str) -> Result<String, String> {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("provider grant {field} must be a string"))
}

fn validate_provider_grant(provider_id: &str, capability: &str) -> Result<(), String> {
    if is_provider_id(provider_id) && is_capability_identifier(capability) {
        return Ok(());
    }
    Err("provider grant must use a versioned provider ID and valid capability".to_string())
}

fn is_provider_id(value: &str) -> bool {
    let Some((name, revision)) = value.rsplit_once('@') else {
        return false;
    };
    !revision.is_empty()
        && !revision.starts_with('0')
        && revision.chars().all(|character| character.is_ascii_digit())
        && revision.parse::<u32>().is_ok_and(|revision| revision > 0)
        && name.split('.').all(is_catalog_component)
        && name.contains('.')
}

fn is_catalog_component(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some('a'..='z'))
        && chars.all(|character| matches!(character, 'a'..='z' | '0'..='9' | '-' | '_'))
}

fn is_capability_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some('a'..='z'))
        && chars.all(|character| matches!(character, 'a'..='z' | '0'..='9' | '-' | '_'))
}

fn split_provider_grant(grant: &str) -> Option<(&str, &str)> {
    grant.split_once("::")
}

fn split_grant(grant: &str) -> Option<(&str, &str)> {
    let (mode, resource) = grant.split_once('(')?;
    Some((mode, resource.strip_suffix(')')?))
}

fn fully_qualified_resource_is_valid(resource: &str) -> bool {
    let parts = resource.split("::").collect::<Vec<_>>();
    parts.len() >= 2 && parts.iter().all(|part| is_identifier(part))
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some('_' | 'a'..='z' | 'A'..='Z'))
        && chars.all(|character| matches!(character, '_' | 'a'..='z' | 'A'..='Z' | '0'..='9'))
}

#[cfg(test)]
mod tests {
    use super::is_provider_id;

    #[test]
    fn provider_ids_require_canonical_positive_revisions() {
        assert!(is_provider_id("agentlang.host.json-callback@2"));
        assert!(!is_provider_id("agentlang.host.json-callback@0"));
        assert!(!is_provider_id("agentlang.host.json-callback@02"));
        assert!(!is_provider_id("agentlang.host.json-callback@+2"));
        assert!(!is_provider_id("agentlang.host.json-callback"));
    }

    #[test]
    fn duplicate_effect_and_provider_grants_are_rejected() {
        let duplicate_effect = br#"{"schema":1,"grants":[{"mode":"read","resource":"alerts::samples"},{"mode":"read","resource":"alerts::samples"}],"provider_grants":[]}"#;
        assert!(
            super::DeploymentPolicy::parse(duplicate_effect)
                .unwrap_err()
                .contains("duplicate deployment grant")
        );
        let duplicate_provider = br#"{"schema":1,"grants":[],"provider_grants":[{"provider_id":"agentlang.host.json-callback@2","capability":"host-callback"},{"provider_id":"agentlang.host.json-callback@2","capability":"host-callback"}]}"#;
        assert!(
            super::DeploymentPolicy::parse(duplicate_provider)
                .unwrap_err()
                .contains("duplicate deployment provider grant")
        );
    }
}
