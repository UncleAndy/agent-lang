use std::collections::BTreeMap;

const MAX_COORDINATE: f64 = 100_000.0;
const PROJECTIONS: [&str; 3] = ["overview", "flow", "data"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PresentationLayout {
    positions: BTreeMap<String, BTreeMap<String, Position>>,
}

impl PresentationLayout {
    pub fn parse_json(source: &str) -> Result<Self, String> {
        let document: serde_json::Value = serde_json::from_str(source)
            .map_err(|error| format!("invalid layout JSON: {error}"))?;
        let root = document
            .as_object()
            .ok_or_else(|| "layout root must be a JSON object".to_owned())?;
        if root.get("schema").and_then(serde_json::Value::as_u64) != Some(1) {
            return Err("unsupported presentation layout schema; expected schema 1".to_owned());
        }
        Ok(Self {
            positions: parse_positions(root.get("positions"))?,
        })
    }

    pub fn position(&self, projection: &str, address: &str) -> Option<&Position> {
        self.positions.get(projection)?.get(address)
    }

    pub fn to_json(&self) -> String {
        let mut projection_maps = serde_json::Map::new();
        for (projection, nodes) in &self.positions {
            let mut node_positions = serde_json::Map::new();
            for (address, position) in nodes {
                node_positions.insert(
                    address.clone(),
                    serde_json::json!({"x": position.x, "y": position.y}),
                );
            }
            projection_maps.insert(
                projection.clone(),
                serde_json::Value::Object(node_positions),
            );
        }
        let document = serde_json::json!({
            "schema": 1,
            "positions": serde_json::Value::Object(projection_maps),
        });
        serde_json::to_string_pretty(&document).expect("presentation layout is serializable")
    }

    pub(crate) fn position_or_default(
        &self,
        projection: &str,
        address: &str,
        index: usize,
    ) -> Position {
        self.position(projection, address)
            .copied()
            .unwrap_or(Position {
                x: 40.0,
                y: 40.0 + index as f64 * 180.0,
            })
    }
}

fn parse_positions(
    value: Option<&serde_json::Value>,
) -> Result<BTreeMap<String, BTreeMap<String, Position>>, String> {
    let projection_maps = value
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "layout positions must be a JSON object".to_owned())?;
    if projection_maps
        .keys()
        .any(|key| !PROJECTIONS.contains(&key.as_str()))
    {
        return Err(
            "layout positions may contain only overview, flow, and data projections".to_owned(),
        );
    }
    PROJECTIONS
        .into_iter()
        .filter_map(|projection| {
            projection_maps
                .get(projection)
                .map(|nodes| (projection, nodes))
        })
        .map(|(projection, nodes)| {
            parse_projection_positions(projection, nodes)
                .map(|positions| (projection.to_owned(), positions))
        })
        .collect()
}

fn parse_projection_positions(
    projection: &str,
    nodes: &serde_json::Value,
) -> Result<BTreeMap<String, Position>, String> {
    let nodes = nodes
        .as_object()
        .ok_or_else(|| format!("layout {projection} positions must be a JSON object"))?;
    nodes
        .iter()
        .map(|(address, coordinates)| {
            let coordinates = coordinates
                .as_object()
                .ok_or_else(|| format!("layout position for {address:?} must be an object"))?;
            Ok((
                address.clone(),
                Position {
                    x: coordinate(coordinates.get("x"), address, "x")?,
                    y: coordinate(coordinates.get("y"), address, "y")?,
                },
            ))
        })
        .collect()
}

fn coordinate(value: Option<&serde_json::Value>, address: &str, axis: &str) -> Result<f64, String> {
    let coordinate = value
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| format!("layout position for {address:?} requires numeric {axis}"))?;
    if !coordinate.is_finite() || !(0.0..=MAX_COORDINATE).contains(&coordinate) {
        return Err(format!(
            "layout position for {address:?} has {axis} outside 0..={MAX_COORDINATE}"
        ));
    }
    Ok(coordinate)
}
