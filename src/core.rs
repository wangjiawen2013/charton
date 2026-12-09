pub mod aesthetics;
/// Physical axes: scale/tick mapping, band geometry and label placement.
pub(crate) mod axis;
pub mod composite;
pub mod context;
pub mod conversion;
pub mod data;
/// Legend packing primitives: one flex-wrap implementation shared by all levels.
pub(crate) mod flow;
/// Font resolution shared by the raster (PNG) and PDF backends.
pub(crate) mod font;
/// GeoJSON ingestion: a FeatureCollection read as vertex rows.
#[cfg(feature = "geo")]
pub(crate) mod geojson;
pub mod guide;
pub mod layer;
pub mod layout;
/// Semantic roles and scopes shared by every render backend.
pub mod semantic;
/// Axis tick placement: how many ticks fit, given the rendered labels.
pub(crate) mod ticks;
pub mod utils;
