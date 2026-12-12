//! GeoJSON ingestion.
//!
//! A chart needs vertices, not a geometry tree. Every position in a
//! `FeatureCollection` becomes one row, and that row also carries the feature's
//! properties plus the bookkeeping that lets a polygon be drawn back:
//!
//! | column | what it holds |
//! |---|---|
//! | `_lon`, `_lat` | the position |
//! | `_geometry_type` | `Point`, `Polygon`, … |
//! | `_part_id` | the path's number within the feature, across all its geometries |
//! | `_ring_id` | which ring of a polygon: 0 is the outline, 1.. are holes |
//! | `_vertex_order` | the vertex's place along its ring |
//! | `_path_id` | `feature_<n>#<path>`, which `path_group` draws as one path |
//!
//! The seven geometry kinds differ only in how deeply `coordinates` nests, so
//! the walker reads one table of nesting levels ([`Layout`]) instead of matching
//! each kind and repeating the same three loops.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::core::data::{ColumnVector, Dataset};
use crate::error::ChartonError;

/// Convert a GeoJSON `FeatureCollection` into a dataset of vertices.
///
/// Property columns are inferred per column: all numbers become a continuous
/// column, all booleans a categorical one, and anything else text.
pub(crate) fn to_dataset(text: &str) -> Result<Dataset, ChartonError> {
    let document: Value = serde_json::from_str(text)
        .map_err(|error| ChartonError::Data(format!("GeoJSON parse error: {error}")))?;

    if document.get("type").and_then(Value::as_str) != Some("FeatureCollection") {
        return Err(ChartonError::Data(
            "Only FeatureCollection is supported".to_string(),
        ));
    }
    let features = document
        .get("features")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ChartonError::Data("GeoJSON: the FeatureCollection has no `features` array".to_string())
        })?;

    // The property columns are whatever the features between them name, in the
    // order they first appear. A feature that leaves a property out gets a null
    // in the rows it contributes.
    let mut columns: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for feature in features {
        for (key, _) in properties(feature).into_iter().flatten() {
            if seen.insert(key.as_str()) {
                columns.push(key.clone());
            }
        }
    }

    let mut property_values: HashMap<&str, Vec<Value>> = HashMap::new();
    for name in &columns {
        property_values.insert(name.as_str(), Vec::new());
    }

    let mut vertices = Vertices::default();
    for (index, feature) in features.iter().enumerate() {
        if !feature.is_object() {
            return Err(bad(format!("feature {index} is not an object")));
        }
        vertices.begin_feature(index);
        let before = vertices.len();

        match feature.get("geometry") {
            None | Some(Value::Null) => {}
            Some(geometry) if geometry.is_object() => vertices.push_geometry(geometry, index)?,
            Some(_) => {
                return Err(bad(format!(
                    "feature {index} has a geometry that is not an object"
                )));
            }
        }

        let added = vertices.len() - before;
        let props = properties(feature);
        for name in &columns {
            let value = props
                .and_then(|props| props.get(name))
                .cloned()
                .unwrap_or(Value::Null);
            let column = property_values
                .get_mut(name.as_str())
                .expect("inserted above");
            column.extend(std::iter::repeat_n(value, added));
        }
    }

    let mut dataset = Dataset::new();
    for name in &columns {
        let values = property_values
            .remove(name.as_str())
            .expect("inserted above");
        dataset.add_column(name, infer_column(values))?;
    }
    dataset.add_column("_lon", vertices.lon)?;
    dataset.add_column("_lat", vertices.lat)?;
    dataset.add_column("_geometry_type", vertices.geometry_type)?;
    dataset.add_column("_part_id", as_i64(vertices.part_id))?;
    dataset.add_column("_ring_id", as_i64(vertices.ring_id))?;
    dataset.add_column("_vertex_order", as_i64(vertices.order))?;
    dataset.add_column("_path_id", vertices.path_id)?;
    Ok(dataset)
}

/// A feature's properties, when it has any.
fn properties(feature: &Value) -> Option<&serde_json::Map<String, Value>> {
    feature.get("properties").and_then(Value::as_object)
}

/// The rows collected so far, with the seven columns a chart reads.
///
/// One struct rather than seven `&mut Vec` arguments: a vertex is always
/// written to all of them at once.
#[derive(Default)]
struct Vertices {
    lon: Vec<f64>,
    lat: Vec<f64>,
    geometry_type: Vec<String>,
    part_id: Vec<u32>,
    ring_id: Vec<u32>,
    order: Vec<u32>,
    path_id: Vec<String>,
    /// The tag of the feature being walked, e.g. `feature_3`.
    feature: String,
    /// The path number where the geometry being walked starts. Numbering is
    /// feature-wide, so the members of a `GeometryCollection` continue one
    /// sequence rather than each starting at zero.
    part_base: u32,
}

impl Vertices {
    const fn len(&self) -> usize {
        self.lon.len()
    }

    /// Start a feature: its rows share a tag, and its paths start at zero.
    fn begin_feature(&mut self, index: usize) {
        self.feature = format!("feature_{index}");
        self.part_base = 0;
    }

    /// Walk one geometry object, emitting a row per position.
    fn push_geometry(&mut self, geometry: &Value, feature: usize) -> Result<(), ChartonError> {
        let kind = geometry
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(format!("feature {feature} has a geometry without a `type`")))?;

        if kind == "GeometryCollection" {
            // A collection is a list of whole geometries, each of its own kind
            // and each with its own part numbering.
            let members = geometry
                .get("geometries")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    bad(format!(
                        "feature {feature}: a GeometryCollection needs a `geometries` array"
                    ))
                })?;
            for member in members {
                self.push_geometry(member, feature)?;
            }
            return Ok(());
        }

        let layout = Layout::of(kind).ok_or_else(|| {
            bad(format!(
                "feature {feature} has an unknown geometry `{kind}`"
            ))
        })?;
        let coordinates = geometry
            .get("coordinates")
            .ok_or_else(|| bad(format!("feature {feature}: `{kind}` has no `coordinates`")))?;
        let mut indices = [0usize; 3];
        self.walk(coordinates, &layout, kind, feature, 0, &mut indices)?;
        self.part_base += paths_in(coordinates, &layout);
        Ok(())
    }

    /// Read one level of `coordinates`, descending until a position is reached.
    fn walk(
        &mut self,
        value: &Value,
        layout: &Layout,
        kind: &str,
        feature: usize,
        level: usize,
        indices: &mut [usize; 3],
    ) -> Result<(), ChartonError> {
        if level == layout.depth {
            let (lon, lat) = position(value).ok_or_else(|| {
                bad(format!(
                    "feature {feature}: a `{kind}` position is not a pair of numbers"
                ))
            })?;
            self.push(
                lon,
                lat,
                kind,
                layout.part_of(indices),
                layout.ring_of(indices),
                layout.order_of(indices),
            );
            return Ok(());
        }

        let items = value.as_array().ok_or_else(|| {
            bad(format!(
                "feature {feature}: `{kind}` coordinates are not nested arrays"
            ))
        })?;
        for (index, item) in items.iter().enumerate() {
            indices[level] = index;
            self.walk(item, layout, kind, feature, level + 1, indices)?;
        }
        Ok(())
    }

    fn push(&mut self, lon: f64, lat: f64, kind: &str, part: u32, ring: u32, order: u32) {
        let part = self.part_base + part;
        self.lon.push(lon);
        self.lat.push(lat);
        self.geometry_type.push(kind.to_string());
        self.part_id.push(part);
        self.ring_id.push(ring);
        self.order.push(order);
        self.path_id.push(format!("{}#{part}", self.feature));
    }
}

/// How many paths a geometry adds, so the next member of a collection starts
/// after them.
fn paths_in(coordinates: &Value, layout: &Layout) -> u32 {
    match layout.part {
        // MultiPoint, MultiLineString and MultiPolygon nest their paths at the
        // first level.
        Some(_) => coordinates.as_array().map_or(0, |items| items.len() as u32),
        // Point, LineString and Polygon are each one path.
        None => 1,
    }
}

/// Which nesting level of `coordinates` carries each bookkeeping index.
///
/// Reading the seven kinds as one table is what keeps the walker short: the
/// kinds differ only in what the levels mean. A `LineString` is one path of
/// positions, a `Polygon` a path of rings of positions, a `MultiPolygon` a
/// path per polygon of rings of positions — `part` is the level that names a
/// path, `ring` the level that names a ring inside it, `order` the position.
struct Layout {
    /// The nesting level by which a vertex is a separate path.
    part: Option<usize>,
    /// The nesting level by which a vertex is a separate ring.
    ring: Option<usize>,
    /// The nesting level of the position itself.
    order: Option<usize>,
    /// How many levels `coordinates` has above a position.
    depth: usize,
}

impl Layout {
    fn of(kind: &str) -> Option<Self> {
        let (part, ring, order) = match kind {
            "Point" => (None, None, None),
            "MultiPoint" => (Some(0), None, None),
            "LineString" => (None, None, Some(0)),
            "MultiLineString" => (Some(0), None, Some(1)),
            "Polygon" => (None, Some(0), Some(1)),
            "MultiPolygon" => (Some(0), Some(1), Some(2)),
            _ => return None,
        };
        let depth = match [part, ring, order].into_iter().flatten().max() {
            Some(deepest) => deepest + 1,
            None => 0,
        };
        Some(Self {
            part,
            ring,
            order,
            depth,
        })
    }

    fn part_of(&self, indices: &[usize; 3]) -> u32 {
        self.part.map_or(0, |level| indices[level] as u32)
    }

    fn ring_of(&self, indices: &[usize; 3]) -> u32 {
        self.ring.map_or(0, |level| indices[level] as u32)
    }

    fn order_of(&self, indices: &[usize; 3]) -> u32 {
        self.order.map_or(0, |level| indices[level] as u32)
    }
}

/// A position as `(longitude, latitude)`; an altitude, if present, is ignored.
fn position(value: &Value) -> Option<(f64, f64)> {
    let coordinates = value.as_array()?;
    Some((
        coordinates.first()?.as_f64()?,
        coordinates.get(1)?.as_f64()?,
    ))
}

fn bad(message: String) -> ChartonError {
    ChartonError::Data(format!("GeoJSON: {message}"))
}

/// The `u32` bookkeeping columns as the dataset's integer type.
fn as_i64(values: Vec<u32>) -> Vec<i64> {
    values.into_iter().map(i64::from).collect()
}

/// Which column type a feature's property values call for.
#[derive(PartialEq)]
enum InferredColumnType {
    Float64,
    Boolean,
    String,
}

/// Build one property column, typed from the values it holds.
///
/// One non-numeric value makes the column text, so an id column of `1`, `2`,
/// `n/a` stays readable instead of half-missing.
fn infer_column(values: Vec<Value>) -> ColumnVector {
    let len = values.len();
    if values.iter().all(Value::is_null) {
        return ColumnVector::String {
            data: vec![String::new(); len],
            validity: Some(vec![0; len.div_ceil(8)]),
        };
    }

    let mut inferred: Option<InferredColumnType> = None;
    for value in values.iter().filter(|value| !value.is_null()) {
        let next = match value {
            Value::Number(_) => InferredColumnType::Float64,
            Value::Bool(_) => InferredColumnType::Boolean,
            _ => InferredColumnType::String,
        };
        inferred = match (inferred, next) {
            (None, next) => Some(next),
            (Some(InferredColumnType::String), _) => Some(InferredColumnType::String),
            (Some(InferredColumnType::Boolean), InferredColumnType::Boolean) => {
                Some(InferredColumnType::Boolean)
            }
            (Some(InferredColumnType::Float64), InferredColumnType::Float64) => {
                Some(InferredColumnType::Float64)
            }
            _ => Some(InferredColumnType::String),
        };
        if inferred == Some(InferredColumnType::String) {
            break;
        }
    }

    match inferred.unwrap_or(InferredColumnType::String) {
        InferredColumnType::Float64 => floats(values),
        InferredColumnType::Boolean => booleans(values),
        InferredColumnType::String => strings(values),
    }
}

fn floats(values: Vec<Value>) -> ColumnVector {
    let len = values.len();
    let mut data = Vec::with_capacity(len);
    let mut validity = vec![0xFFu8; len.div_ceil(8)];
    for (index, value) in values.iter().enumerate() {
        match value.as_f64() {
            Some(number) => data.push(number),
            None => {
                data.push(f64::NAN);
                clear_bit(&mut validity, index);
            }
        }
    }
    ColumnVector::Float64 {
        data,
        validity: Some(validity),
    }
}

fn booleans(values: Vec<Value>) -> ColumnVector {
    let len = values.len();
    let mut data = Vec::with_capacity(len);
    let mut validity = vec![0xFFu8; len.div_ceil(8)];
    for (index, value) in values.iter().enumerate() {
        match value.as_bool() {
            Some(flag) => data.push(flag),
            None => {
                data.push(false);
                clear_bit(&mut validity, index);
            }
        }
    }
    ColumnVector::Boolean {
        data,
        validity: Some(validity),
    }
}

fn strings(values: Vec<Value>) -> ColumnVector {
    let len = values.len();
    let mut data = Vec::with_capacity(len);
    let mut validity = vec![0xFFu8; len.div_ceil(8)];
    for (index, value) in values.iter().enumerate() {
        if value.is_null() {
            data.push(String::new());
            clear_bit(&mut validity, index);
        } else if let Some(text) = value.as_str() {
            data.push(text.to_string());
        } else {
            // A number or a nested object in a text column keeps its JSON
            // spelling rather than disappearing.
            data.push(value.to_string());
        }
    }
    ColumnVector::String {
        data,
        validity: Some(validity),
    }
}

/// Mark `index` as missing in a validity bitmap.
const fn clear_bit(validity: &mut [u8], index: usize) {
    validity[index / 8] &= !(1 << (index % 8));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One feature per geometry kind, each with a single `name` property so a
    /// row can be traced back to the feature it came from.
    const EVERY_KIND: &str = r#"{
      "type": "FeatureCollection",
      "features": [
        {"type": "Feature", "properties": {"name": "point"},
         "geometry": {"type": "Point", "coordinates": [1.0, 2.0]}},
        {"type": "Feature", "properties": {"name": "multipoint"},
         "geometry": {"type": "MultiPoint", "coordinates": [[1.0, 2.0], [3.0, 4.0]]}},
        {"type": "Feature", "properties": {"name": "line"},
         "geometry": {"type": "LineString", "coordinates": [[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]]}},
        {"type": "Feature", "properties": {"name": "multiline"},
         "geometry": {"type": "MultiLineString",
                      "coordinates": [[[1.0, 2.0], [3.0, 4.0]], [[5.0, 6.0], [7.0, 8.0]]]}},
        {"type": "Feature", "properties": {"name": "polygon"},
         "geometry": {"type": "Polygon", "coordinates": [
           [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 0.0]],
           [[1.0, 1.0], [2.0, 1.0], [2.0, 2.0]]]}},
        {"type": "Feature", "properties": {"name": "multipolygon"},
         "geometry": {"type": "MultiPolygon", "coordinates": [
           [[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]],
           [[[2.0, 2.0], [3.0, 2.0], [3.0, 3.0]]]]}}
      ]
    }"#;

    fn load(text: &str) -> Dataset {
        to_dataset(text).expect("a dataset")
    }

    /// One column as strings, so the bookkeeping columns can be compared to
    /// literals.
    fn column(dataset: &Dataset, name: &str) -> Vec<String> {
        (0..dataset.height())
            .map(|row| dataset.get(name, row).to_string().unwrap_or_default())
            .collect()
    }

    /// The `(type, part, ring, order)` of every row that belongs to `feature`,
    /// found through the `name` property each feature carries.
    fn vertices_of(dataset: &Dataset, feature: &str) -> Vec<(String, String, String, String)> {
        let names = column(dataset, "name");
        let kinds = column(dataset, "_geometry_type");
        let parts = column(dataset, "_part_id");
        let rings = column(dataset, "_ring_id");
        let orders = column(dataset, "_vertex_order");
        (0..dataset.height())
            .filter(|row| names[*row] == feature)
            .map(|row| {
                (
                    kinds[row].clone(),
                    parts[row].clone(),
                    rings[row].clone(),
                    orders[row].clone(),
                )
            })
            .collect()
    }

    /// The nesting levels are the only difference between the seven kinds, so
    /// each kind is pinned by the rows it produces.
    #[test]
    fn the_nesting_of_each_kind_becomes_part_ring_and_order() {
        let dataset = load(EVERY_KIND);
        let one = |kind: &str| {
            (
                kind.to_string(),
                "0".to_string(),
                "0".to_string(),
                "0".to_string(),
            )
        };

        assert_eq!(vertices_of(&dataset, "point"), [one("Point")]);

        // Every point of a MultiPoint is its own path.
        assert_eq!(
            vertices_of(&dataset, "multipoint"),
            [
                (
                    "MultiPoint".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string()
                ),
                (
                    "MultiPoint".to_string(),
                    "1".to_string(),
                    "0".to_string(),
                    "0".to_string()
                ),
            ]
        );

        // A LineString is one path, and the order runs along it.
        assert_eq!(vertices_of(&dataset, "line").len(), 3);
        assert_eq!(
            vertices_of(&dataset, "line")
                .iter()
                .map(|row| row.3.as_str())
                .collect::<Vec<_>>(),
            ["0", "1", "2"]
        );

        // A MultiLineString is one path per line; rings are not involved.
        assert_eq!(
            vertices_of(&dataset, "multiline")
                .iter()
                .map(|row| (row.1.as_str(), row.2.as_str(), row.3.as_str()))
                .collect::<Vec<_>>(),
            [
                ("0", "0", "0"),
                ("0", "0", "1"),
                ("1", "0", "0"),
                ("1", "0", "1"),
            ]
        );

        // A Polygon is one path of rings: the outline, then the hole.
        assert_eq!(
            vertices_of(&dataset, "polygon")
                .iter()
                .map(|row| (row.1.as_str(), row.2.as_str(), row.3.as_str()))
                .collect::<Vec<_>>(),
            [
                ("0", "0", "0"),
                ("0", "0", "1"),
                ("0", "0", "2"),
                ("0", "0", "3"),
                ("0", "1", "0"),
                ("0", "1", "1"),
                ("0", "1", "2"),
            ]
        );

        // A MultiPolygon is one path per polygon, each with its own rings.
        assert_eq!(
            vertices_of(&dataset, "multipolygon")
                .iter()
                .map(|row| (row.1.as_str(), row.2.as_str(), row.3.as_str()))
                .collect::<Vec<_>>(),
            [
                ("0", "0", "0"),
                ("0", "0", "1"),
                ("0", "0", "2"),
                ("1", "0", "0"),
                ("1", "0", "1"),
                ("1", "0", "2"),
            ]
        );
    }

    #[test]
    fn a_path_id_names_the_feature_and_the_path() {
        let dataset = load(EVERY_KIND);
        let paths = column(&dataset, "_path_id");
        // The multipolygon is the sixth feature and its second ring-bearing
        // polygon is path 1.
        let second_polygon = dataset.height() - 3;
        assert_eq!(paths[second_polygon], "feature_5#1");
        assert_eq!(paths[0], "feature_0#0");
    }

    #[test]
    fn a_geometry_collection_keeps_each_members_kind() {
        let dataset = load(
            r#"{"type": "FeatureCollection", "features": [
                 {"type": "Feature", "properties": {"name": "c"},
                  "geometry": {"type": "GeometryCollection", "geometries": [
                    {"type": "Point", "coordinates": [9.0, 9.0]},
                    {"type": "LineString", "coordinates": [[0.0, 0.0], [1.0, 1.0]]}]}}
               ]}"#,
        );
        assert_eq!(dataset.height(), 3);
        assert_eq!(
            column(&dataset, "_geometry_type"),
            ["Point", "LineString", "LineString"]
        );
        assert_eq!(column(&dataset, "_vertex_order"), ["0", "0", "1"]);
        // The point is the collection's path 0, the line its path 1.
        assert_eq!(
            column(&dataset, "_path_id"),
            ["feature_0#0", "feature_0#1", "feature_0#1"]
        );
        assert_eq!(column(&dataset, "_part_id"), ["0", "1", "1"]);
    }

    #[test]
    fn a_geometry_collection_numbers_member_paths_consecutively() {
        // Both members are polygons with their own part 0 and ring 0. Path
        // numbering is feature-wide, so the second polygon is path 1.
        let dataset = load(
            r#"{"type": "FeatureCollection", "features": [
                 {"type": "Feature", "properties": {"name": "two-polygons"},
                  "geometry": {"type": "GeometryCollection", "geometries": [
                    {"type": "Polygon", "coordinates": [
                      [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]]]},
                    {"type": "Polygon", "coordinates": [
                      [[10.0, 10.0], [11.0, 10.0], [10.0, 11.0], [10.0, 10.0]]]}]}}
               ]}"#,
        );
        assert_eq!(
            column(&dataset, "_path_id"),
            ["feature_0#0"; 4]
                .into_iter()
                .chain(["feature_0#1"; 4])
                .collect::<Vec<_>>()
        );
        assert_eq!(
            column(&dataset, "_part_id"),
            ["0"; 4].into_iter().chain(["1"; 4]).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_property_is_repeated_on_every_vertex_of_its_feature() {
        let dataset = load(EVERY_KIND);
        // The polygon has seven vertices, so its single property appears seven
        // times, and the feature that leaves the property out gets nulls.
        assert_eq!(
            column(&dataset, "name")
                .iter()
                .filter(|n| *n == "polygon")
                .count(),
            7
        );
        assert_eq!(dataset.height(), 1 + 2 + 3 + 4 + 7 + 6);
    }

    #[test]
    fn a_feature_without_geometry_contributes_no_rows() {
        let dataset = load(
            r#"{"type": "FeatureCollection", "features": [
                 {"type": "Feature", "properties": {"name": "none"}, "geometry": null},
                 {"type": "Feature", "properties": {"name": "absent"}},
                 {"type": "Feature", "properties": {"name": "real"},
                  "geometry": {"type": "Point", "coordinates": [1.0, 2.0]}}
               ]}"#,
        );
        assert_eq!(dataset.height(), 1);
        assert_eq!(column(&dataset, "name"), ["real"]);
    }

    #[test]
    fn an_altitude_is_ignored() {
        let dataset = load(
            r#"{"type": "FeatureCollection", "features": [
                 {"type": "Feature", "properties": {},
                  "geometry": {"type": "Point", "coordinates": [11.0, 48.0, 519.0]}}
               ]}"#,
        );
        assert_eq!(dataset.get("_lon", 0).to_f64(), Some(11.0));
        assert_eq!(dataset.get("_lat", 0).to_f64(), Some(48.0));
    }

    #[test]
    fn only_a_feature_collection_is_read() {
        let error = to_dataset(r#"{"type": "Feature", "geometry": null}"#).expect_err("refused");
        assert!(
            error.to_string().contains("Only FeatureCollection"),
            "{error}"
        );
    }

    #[test]
    fn a_malformed_position_names_the_feature_and_the_kind() {
        let error = to_dataset(
            r#"{"type": "FeatureCollection", "features": [
                 {"type": "Feature", "properties": {},
                  "geometry": {"type": "Polygon", "coordinates": [[1.0, 2.0]]}}
               ]}"#,
        )
        .expect_err("refused");
        let text = error.to_string();
        assert!(
            text.contains("feature 0") && text.contains("Polygon"),
            "{text}"
        );
    }
}
