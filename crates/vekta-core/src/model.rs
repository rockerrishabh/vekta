use std::collections::{BTreeMap, HashMap, HashSet};

use kurbo::{Affine, Point, Rect};
use peniko::Color;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::CoreError;
use crate::math::{
    NodePose, box_intersects_aabb, corners_of_box, is_orthogonal_angle_deg, local_affine,
};

/// Current schema version for serialized `Document` payloads.
pub const CURRENT_DOCUMENT_SCHEMA_VERSION: u32 = 3;
pub const MAX_DOCUMENT_NODES: usize = 100_000;
pub const MAX_HIERARCHY_DEPTH: usize = 256;
pub const MAX_DOCUMENT_GUIDES: usize = 100_000;
/// Maximum magnitude for newly authored geometry values (positions and
/// dimensions entering through commands). Derived from representation
/// constraints, not aesthetics: core math is f64, but renderer encoding
/// narrows to f32 (max ≈3.4e38) during transform composition, where sums
/// and products of authored values occur. At 1e15 every such intermediate
/// (≤ ~1e30 for pairwise products, ≤ ~3e15 for spans) stays far below the
/// f32 ceiling, so authored geometry can never overflow into inf/NaN at
/// encode time. This bounds *new* geometry only: persisted-document
/// validation deliberately remains finite-only, so historical files with
/// larger finite values still load, save, and round-trip (their editing
/// to new extreme values is rejected at the command boundary).
pub const MAX_GEOMETRY_MAGNITUDE: f64 = 1.0e15;

fn default_true() -> bool {
    true
}

/// Unique identifier for a Vekta document.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct DocumentId(pub Uuid);

impl DocumentId {
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for DocumentId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for DocumentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Stable identifier for any node in the scene graph.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct NodeId(pub Uuid);

impl NodeId {
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for NodeId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Unique identifier for a committed editor transaction.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct TransactionId(pub Uuid);

impl TransactionId {
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for TransactionId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for TransactionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Straight (unpremultiplied) 8-bit sRGB + Alpha color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const DEFAULT_RECT_FILL: Self = Self::rgb(59, 130, 246);

    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Converts to a `peniko::Color` in sRGB.
    #[must_use]
    pub fn to_peniko(self) -> Color {
        Color::from_rgba8(self.r, self.g, self.b, self.a)
    }

    /// Composites `self` over `backdrop` using straight sRGB alpha blending.
    #[must_use]
    pub fn composite_over(self, backdrop: Self) -> Self {
        if self.a == 255 {
            return self;
        }
        if self.a == 0 {
            return backdrop;
        }
        let a = f64::from(self.a) / 255.0;
        let inv_a = 1.0 - a;
        let out_r = (f64::from(self.r) * a + f64::from(backdrop.r) * inv_a).round();
        let out_g = (f64::from(self.g) * a + f64::from(backdrop.g) * inv_a).round();
        let out_b = (f64::from(self.b) * a + f64::from(backdrop.b) * inv_a).round();
        let out_a = (f64::from(self.a) + f64::from(backdrop.a) * inv_a).round();
        Self::rgba(
            out_r.clamp(0.0, 255.0) as u8,
            out_g.clamp(0.0, 255.0) as u8,
            out_b.clamp(0.0, 255.0) as u8,
            out_a.clamp(0.0, 255.0) as u8,
        )
    }

    /// Computes WCAG relative luminance in `[0.0, 1.0]`.
    #[must_use]
    pub fn relative_luminance(self) -> f64 {
        fn channel(v: u8) -> f64 {
            let s = f64::from(v) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// Returns `true` when dark foreground contrast is appropriate over `self`.
    #[must_use]
    pub fn is_light(self) -> bool {
        self.relative_luminance() > 0.179
    }

    /// Formats as `#RRGGBB` when opaque, or `#RRGGBBAA` when translucent.
    #[must_use]
    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }

    /// Parses `#RRGGBB`, `#RRGGBBAA`, or `#RGB` hex strings.
    pub fn from_hex(input: &str) -> Result<Self, CoreError> {
        let text = input.trim();
        let trimmed = text.strip_prefix('#').unwrap_or(text);
        // Branch on char count, never byte length: slicing a string at
        // offsets derived from byte length panics when a multi-byte char
        // makes the byte length coincide with a valid hex length.
        let chars: Vec<char> = trimmed.chars().collect();
        let parse_pair = |a: char, b: char| -> Result<u8, CoreError> {
            let mut pair = String::with_capacity(2);
            pair.push(a);
            pair.push(b);
            u8::from_str_radix(&pair, 16).map_err(|_| CoreError::InvalidColor(input.to_string()))
        };
        let parse_nib = |c: char| -> Result<u8, CoreError> { parse_pair(c, c) };
        match chars.len() {
            3 => Ok(Self::rgb(
                parse_nib(chars[0])?,
                parse_nib(chars[1])?,
                parse_nib(chars[2])?,
            )),
            6 => Ok(Self::rgb(
                parse_pair(chars[0], chars[1])?,
                parse_pair(chars[2], chars[3])?,
                parse_pair(chars[4], chars[5])?,
            )),
            8 => Ok(Self::rgba(
                parse_pair(chars[0], chars[1])?,
                parse_pair(chars[2], chars[3])?,
                parse_pair(chars[4], chars[5])?,
                parse_pair(chars[6], chars[7])?,
            )),
            _ => Err(CoreError::InvalidColor(input.to_string())),
        }
    }
}

/// M02.9 appearance contract (P8 gate): the single authoritative source
/// for document appearance defaults, consumed by the engine and mirrored
/// by the frontend (`src/lib/appearance.ts`, consistency-tested).
///
/// - Fill: [`RgbaColor::DEFAULT_RECT_FILL`] (opaque).
/// - Stroke: no stroke attribute exists in the current document model;
///   the default is therefore *no stroke*. M03a shape work must consume
///   this constant rather than inventing a second default.
/// - Opacity: fully opaque (`a = 255`, i.e. 100%) for new content.
/// - Corner radius: rectangles render with square corners (radius 0);
///   there is no corner-radius attribute yet.
///
/// These values describe current behaviour exactly; introducing them
/// changes no rendering, serialization, or document compatibility.
pub const DEFAULT_STROKE: Option<RgbaColor> = None;
/// Default opacity for new content, as a straight alpha byte (255 = opaque).
pub const DEFAULT_OPACITY_ALPHA: u8 = 255;
/// Default corner radius for new rect content (square corners today).
pub const DEFAULT_CORNER_RADIUS: f64 = 0.0;

/// Orientation axis for a page guide line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GuideAxis {
    Horizontal,
    Vertical,
}

/// A per-page alignment guide positioned in page coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Guide {
    pub id: NodeId,
    pub axis: GuideAxis,
    pub position: f64,
}

/// Page surface presentation mode (schema v3, additive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageSurface {
    /// Finite artboard with stored dimensions (all v1/v2 pages;
    /// the serde default for documents without the field).
    #[default]
    LegacyBounded,
    /// Continuous canvas: stored dimensions are ignored (0x0) and
    /// `background` is the canvas background color.
    Infinite,
}

/// A top-level page artboard in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageNode {
    pub id: NodeId,
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub background: RgbaColor,
    #[serde(default)]
    pub surface: PageSurface,
    /// Ordered bottom-to-top child node IDs on this page.
    pub children: Vec<NodeId>,
    /// Optional per-page alignment guides in page coordinates.
    #[serde(default)]
    pub guides: Vec<Guide>,
}

impl PageNode {
    #[must_use]
    pub fn to_kurbo_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }
}

/// A rectangular container artboard/frame with explicit dimensions and optional clipping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FrameNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub fill: Option<RgbaColor>,
    #[serde(default = "default_true")]
    pub clip_content: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Ordered bottom-to-top direct child node IDs.
    pub children: Vec<NodeId>,
}

impl FrameNode {
    #[must_use]
    pub fn local_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }

    #[must_use]
    pub fn local_affine(&self) -> Affine {
        local_affine(self.x, self.y, self.width, self.height, self.rotation_deg)
    }
}

/// A container group whose bounds tightly enclose its children along the group's own axes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GroupNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Ordered bottom-to-top direct child node IDs.
    pub children: Vec<NodeId>,
}

impl GroupNode {
    #[must_use]
    pub fn local_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }

    #[must_use]
    pub fn local_affine(&self) -> Affine {
        local_affine(self.x, self.y, self.width, self.height, self.rotation_deg)
    }
}

/// A rectangle shape node transformed relative to its parent container.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RectNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    pub fill: RgbaColor,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
}

impl RectNode {
    #[must_use]
    pub fn to_kurbo_rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.x + self.width, self.y + self.height)
    }

    #[must_use]
    pub fn local_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }

    #[must_use]
    pub fn local_affine(&self) -> Affine {
        local_affine(self.x, self.y, self.width, self.height, self.rotation_deg)
    }

    #[must_use]
    pub fn contains_point(&self, parent_x: f64, parent_y: f64) -> bool {
        let local_pt = self.local_affine().inverse() * Point::new(parent_x, parent_y);
        self.local_rect().contains(local_pt)
    }
}

/// Scene graph node variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    Page(PageNode),
    Frame(FrameNode),
    Group(GroupNode),
    Rect(RectNode),
}

impl Node {
    #[must_use]
    pub fn id(&self) -> NodeId {
        match self {
            Self::Page(p) => p.id,
            Self::Frame(f) => f.id,
            Self::Group(g) => g.id,
            Self::Rect(r) => r.id,
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Page(p) => &p.name,
            Self::Frame(f) => &f.name,
            Self::Group(g) => &g.name,
            Self::Rect(r) => &r.name,
        }
    }

    #[must_use]
    pub fn children(&self) -> Option<&[NodeId]> {
        match self {
            Self::Page(p) => Some(&p.children),
            Self::Frame(f) => Some(&f.children),
            Self::Group(g) => Some(&g.children),
            Self::Rect(_) => None,
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<NodeId>> {
        match self {
            Self::Page(p) => Some(&mut p.children),
            Self::Frame(f) => Some(&mut f.children),
            Self::Group(g) => Some(&mut g.children),
            Self::Rect(_) => None,
        }
    }

    #[must_use]
    pub fn is_visible(&self) -> bool {
        match self {
            Self::Page(_) => true,
            Self::Frame(f) => f.visible,
            Self::Group(g) => g.visible,
            Self::Rect(r) => r.visible,
        }
    }

    #[must_use]
    pub fn is_locked(&self) -> bool {
        match self {
            Self::Page(_) => false,
            Self::Frame(f) => f.locked,
            Self::Group(g) => g.locked,
            Self::Rect(r) => r.locked,
        }
    }

    #[must_use]
    pub fn size(&self) -> (f64, f64) {
        match self {
            Self::Page(p) => (p.width, p.height),
            Self::Frame(f) => (f.width, f.height),
            Self::Group(g) => (g.width, g.height),
            Self::Rect(r) => (r.width, r.height),
        }
    }

    #[must_use]
    pub fn local_affine(&self) -> Affine {
        match self {
            Self::Page(_) => Affine::IDENTITY,
            Self::Frame(f) => f.local_affine(),
            Self::Group(g) => g.local_affine(),
            Self::Rect(r) => r.local_affine(),
        }
    }
}

/// Authoritative Vekta document state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Document {
    pub schema_version: u32,
    pub id: DocumentId,
    pub title: String,
    pub revision: u64,
    /// Legacy v1 `active_page` hint deserialized solely to seed initial `EditorSession` selection.
    #[serde(default, rename = "active_page", skip_serializing)]
    pub legacy_active_page: Option<NodeId>,
    pub pages: Vec<NodeId>,
    pub nodes: BTreeMap<NodeId, Node>,
}

fn validate_dimensions(id: NodeId, width: f64, height: f64) -> Result<(), CoreError> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(CoreError::InvalidGeometry {
            node_id: id,
            reason: "width and height must be finite and positive".to_string(),
        });
    }
    Ok(())
}

fn validate_geometry(
    id: NodeId,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation_deg: f64,
) -> Result<(), CoreError> {
    validate_dimensions(id, width, height)?;
    if !x.is_finite() || !y.is_finite() || !rotation_deg.is_finite() {
        return Err(CoreError::InvalidGeometry {
            node_id: id,
            reason: "position and rotation must be finite".to_string(),
        });
    }
    Ok(())
}

impl Document {
    pub const DEFAULT_PAGE_WIDTH: f64 = 1440.0;
    pub const DEFAULT_PAGE_HEIGHT: f64 = 900.0;

    /// Validates scene-graph ownership, references, geometry, and resource bounds.
    pub fn validate(&self) -> Result<(), CoreError> {
        let invalid = |message: String| CoreError::InvalidDocument(message);
        if self.schema_version == 0 {
            return Err(invalid("schema_version must be at least 1".to_string()));
        }
        if self.schema_version > CURRENT_DOCUMENT_SCHEMA_VERSION {
            return Err(CoreError::UnsupportedNewerFormat {
                found: self.schema_version,
                max_supported: CURRENT_DOCUMENT_SCHEMA_VERSION,
            });
        }
        if self.id.0.is_nil() {
            return Err(invalid("document id must not be nil".to_string()));
        }
        if self.pages.is_empty() {
            return Err(invalid(
                "document must contain at least one page".to_string(),
            ));
        }
        if self.pages.len() > MAX_DOCUMENT_NODES || self.nodes.len() > MAX_DOCUMENT_NODES {
            return Err(invalid(format!(
                "document exceeds the maximum of {MAX_DOCUMENT_NODES} nodes"
            )));
        }

        let page_ids: HashSet<NodeId> = self.pages.iter().copied().collect();
        if page_ids.len() != self.pages.len() {
            return Err(invalid("page list contains duplicate ids".to_string()));
        }
        let mut owners = HashMap::new();
        let mut all_ids: HashSet<NodeId> = HashSet::with_capacity(self.nodes.len());
        let mut guide_count = 0usize;

        for (&key, node) in &self.nodes {
            if key.0.is_nil() {
                return Err(invalid("node id must not be nil".to_string()));
            }
            if key != node.id() {
                return Err(invalid(format!(
                    "node map key {key} does not match contained node id {}",
                    node.id()
                )));
            }
            all_ids.insert(key);

            match node {
                Node::Page(page) => {
                    match page.surface {
                        PageSurface::LegacyBounded => {
                            validate_dimensions(page.id, page.width, page.height)?;
                        }
                        PageSurface::Infinite => {
                            // Canonical form: infinite pages carry exactly
                            // zero dimensions (see CreatePage invariant).
                            if page.width != 0.0 || page.height != 0.0 {
                                return Err(CoreError::InvalidGeometry {
                                    node_id: page.id,
                                    reason: "infinite page dimensions must be zero".to_string(),
                                });
                            }
                        }
                    }
                    if !page_ids.contains(&page.id) {
                        return Err(invalid(format!(
                            "page node {} is missing from the page list",
                            page.id
                        )));
                    }
                    guide_count = guide_count.saturating_add(page.guides.len());
                    if guide_count > MAX_DOCUMENT_GUIDES {
                        return Err(invalid(format!(
                            "document exceeds the maximum of {MAX_DOCUMENT_GUIDES} guides"
                        )));
                    }
                    for guide in &page.guides {
                        if guide.id.0.is_nil() {
                            return Err(invalid("guide id must not be nil".to_string()));
                        }
                        if !guide.position.is_finite() {
                            return Err(invalid(format!(
                                "guide {} has a non-finite position",
                                guide.id
                            )));
                        }
                    }
                }
                Node::Frame(frame) => {
                    validate_geometry(
                        frame.id,
                        frame.x,
                        frame.y,
                        frame.width,
                        frame.height,
                        frame.rotation_deg,
                    )?;
                }
                Node::Group(group) => {
                    validate_geometry(
                        group.id,
                        group.x,
                        group.y,
                        group.width,
                        group.height,
                        group.rotation_deg,
                    )?;
                }
                Node::Rect(rect) => {
                    validate_geometry(
                        rect.id,
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        rect.rotation_deg,
                    )?;
                }
            }

            if let Some(children) = node.children() {
                let mut local_children = HashSet::with_capacity(children.len());
                for &child_id in children {
                    if !local_children.insert(child_id) {
                        return Err(invalid(format!(
                            "container {key} lists child {child_id} more than once"
                        )));
                    }
                    let Some(child) = self.nodes.get(&child_id) else {
                        return Err(invalid(format!(
                            "container {key} references missing child {child_id}"
                        )));
                    };
                    if matches!(child, Node::Page(_)) {
                        return Err(invalid(format!(
                            "page {child_id} cannot be owned by container {key}"
                        )));
                    }
                    if let Some(previous_parent) = owners.insert(child_id, key) {
                        return Err(invalid(format!(
                            "node {child_id} is owned by both {previous_parent} and {key}"
                        )));
                    }
                }
            }
        }

        for &page_id in &self.pages {
            if !matches!(self.nodes.get(&page_id), Some(Node::Page(_))) {
                return Err(invalid(format!(
                    "page list references missing or non-page node {page_id}"
                )));
            }
            if owners.contains_key(&page_id) {
                return Err(invalid(format!("page {page_id} has a parent container")));
            }
        }
        for (&node_id, node) in &self.nodes {
            if matches!(node, Node::Page(_)) {
                if !page_ids.contains(&node_id) {
                    return Err(invalid(format!(
                        "page node {node_id} is missing from the page list"
                    )));
                }
            } else if !owners.contains_key(&node_id) {
                return Err(invalid(format!("node {node_id} has no parent container")));
            }
        }
        for &page_id in self.nodes.keys() {
            if let Some(Node::Page(page)) = self.nodes.get(&page_id) {
                for guide in &page.guides {
                    if !all_ids.insert(guide.id) {
                        return Err(invalid(format!(
                            "guide id {} duplicates another document id",
                            guide.id
                        )));
                    }
                }
            }
        }
        if let Some(active_page) = self.legacy_active_page
            && !matches!(self.nodes.get(&active_page), Some(Node::Page(_)))
        {
            return Err(invalid(format!(
                "legacy active_page references missing or non-page node {active_page}"
            )));
        }

        let mut colors = HashMap::with_capacity(self.nodes.len());
        for &start in self.nodes.keys() {
            let mut path = Vec::new();
            let mut current = start;
            loop {
                match colors.get(&current) {
                    Some(1) => {
                        return Err(invalid(format!(
                            "scene graph contains a cycle through node {current}"
                        )));
                    }
                    Some(2) => break,
                    _ => {}
                }
                colors.insert(current, 1);
                path.push(current);
                let Some(&parent_id) = owners.get(&current) else {
                    break;
                };
                current = parent_id;
            }
            for node_id in path {
                colors.insert(node_id, 2);
            }
        }

        let mut reachable = HashSet::with_capacity(self.nodes.len());
        let mut pending: Vec<(NodeId, usize)> =
            self.pages.iter().copied().map(|id| (id, 0)).collect();
        while let Some((node_id, depth)) = pending.pop() {
            if depth > MAX_HIERARCHY_DEPTH {
                return Err(invalid(format!(
                    "scene hierarchy exceeds the maximum depth of {MAX_HIERARCHY_DEPTH}"
                )));
            }
            if !reachable.insert(node_id) {
                return Err(invalid(format!(
                    "scene graph reaches node {node_id} more than once"
                )));
            }
            if let Some(children) = self.nodes.get(&node_id).and_then(Node::children) {
                pending.extend(children.iter().copied().map(|id| (id, depth + 1)));
            }
        }
        if reachable.len() != self.nodes.len() {
            return Err(invalid(format!(
                "scene contains {} unreachable nodes",
                self.nodes.len() - reachable.len()
            )));
        }

        Ok(())
    }

    /// Default canvas background for infinite pages in new documents.
    pub const DEFAULT_CANVAS_BACKGROUND: RgbaColor = RgbaColor::rgb(232, 232, 232);

    /// Creates a new blank document with one infinite-canvas `Page 1`.
    #[must_use]
    pub fn new_default(title: impl Into<String>) -> Self {
        let page_id = NodeId::new();
        let page = PageNode {
            id: page_id,
            name: "Page 1".to_string(),
            width: 0.0,
            height: 0.0,
            background: Self::DEFAULT_CANVAS_BACKGROUND,
            surface: PageSurface::Infinite,
            children: Vec::new(),
            guides: Vec::new(),
        };
        let mut nodes = BTreeMap::new();
        nodes.insert(page_id, Node::Page(page));
        Self {
            schema_version: CURRENT_DOCUMENT_SCHEMA_VERSION,
            id: DocumentId::new(),
            title: title.into(),
            revision: 0,
            legacy_active_page: None,
            pages: vec![page_id],
            nodes,
        }
    }

    /// Resolves the initial active page ID (`legacy_active_page` if valid, otherwise `pages[0]`).
    #[must_use]
    pub fn initial_active_page(&self) -> Option<NodeId> {
        self.legacy_active_page
            .filter(|id| {
                self.pages.contains(id) && matches!(self.nodes.get(id), Some(Node::Page(_)))
            })
            .or_else(|| self.pages.first().copied())
    }

    /// Returns the `PageNode` for the given `page_id`.
    pub fn page_node(&self, page_id: NodeId) -> Result<&PageNode, CoreError> {
        match self.nodes.get(&page_id) {
            Some(Node::Page(page)) => Ok(page),
            Some(_) => Err(CoreError::NotAPage(page_id)),
            None => Err(CoreError::NodeNotFound(page_id)),
        }
    }

    /// Finds the immediate parent container ID (`Page`, `Frame`, or `Group`) of `node_id`.
    #[must_use]
    pub fn parent_of(&self, node_id: NodeId) -> Option<NodeId> {
        for (&id, node) in &self.nodes {
            if let Some(children) = node.children()
                && children.contains(&node_id)
            {
                return Some(id);
            }
        }
        None
    }

    /// Finds the ancestor page ID containing `node_id` (or `node_id` itself if it is a page).
    #[must_use]
    pub fn parent_page_of(&self, node_id: NodeId) -> Option<NodeId> {
        let mut cur = node_id;
        let mut visited = HashSet::new();
        while visited.insert(cur) {
            match self.nodes.get(&cur) {
                Some(Node::Page(_)) => return Some(cur),
                Some(_) => {
                    cur = self.parent_of(cur)?;
                }
                None => return None,
            }
        }
        None
    }

    /// Returns `true` if `node_id == ancestor_id` or `node_id` sits anywhere inside `ancestor_id`.
    #[must_use]
    pub fn is_descendant_of(&self, ancestor_id: NodeId, node_id: NodeId) -> bool {
        let mut cur = Some(node_id);
        let mut visited = HashSet::new();
        while let Some(id) = cur {
            if id == ancestor_id {
                return true;
            }
            if !visited.insert(id) {
                break;
            }
            cur = self.parent_of(id);
        }
        false
    }

    /// Returns `true` when `node_id` and all of its ancestors are visible.
    #[must_use]
    pub fn is_effectively_visible(&self, node_id: NodeId) -> bool {
        let mut cur = Some(node_id);
        let mut visited = HashSet::new();
        while let Some(id) = cur {
            if !visited.insert(id) {
                return false;
            }
            let Some(node) = self.nodes.get(&id) else {
                return false;
            };
            if !node.is_visible() {
                return false;
            }
            if matches!(node, Node::Page(_)) {
                return true;
            }
            cur = self.parent_of(id);
        }
        true
    }

    /// Returns `true` when `node_id` or any ancestor is locked.
    #[must_use]
    pub fn is_effectively_locked(&self, node_id: NodeId) -> bool {
        let mut cur = Some(node_id);
        let mut visited = HashSet::new();
        while let Some(id) = cur {
            if !visited.insert(id) {
                return true;
            }
            let Some(node) = self.nodes.get(&id) else {
                return false;
            };
            if node.is_locked() {
                return true;
            }
            if matches!(node, Node::Page(_)) {
                return false;
            }
            cur = self.parent_of(id);
        }
        false
    }

    /// Computes the accumulated page-space transform for `node_id`.
    pub fn world_transform(&self, node_id: NodeId) -> Result<Affine, CoreError> {
        let mut chain = Vec::new();
        let mut cur = node_id;
        let mut visited = HashSet::new();
        loop {
            if !visited.insert(cur) {
                return Err(CoreError::CyclicReparent {
                    node_id,
                    parent_id: cur,
                });
            }
            let node = self.nodes.get(&cur).ok_or(CoreError::NodeNotFound(cur))?;
            chain.push(node.local_affine());
            if matches!(node, Node::Page(_)) {
                break;
            }
            let Some(parent_id) = self.parent_of(cur) else {
                break;
            };
            cur = parent_id;
        }
        let mut world = Affine::IDENTITY;
        for xform in chain.into_iter().rev() {
            world *= xform;
        }
        Ok(world)
    }

    /// Computes the accumulated page-space transform of `node_id`'s parent container.
    pub fn parent_world_transform(&self, node_id: NodeId) -> Result<Affine, CoreError> {
        let _ = self
            .nodes
            .get(&node_id)
            .ok_or(CoreError::NodeNotFound(node_id))?;
        match self.parent_of(node_id) {
            Some(parent_id) => self.world_transform(parent_id),
            None => Ok(Affine::IDENTITY),
        }
    }

    /// Computes the four page-space corners `[TL, TR, BR, BL]` of `node_id`.
    pub fn world_corners(&self, node_id: NodeId) -> Result<[Point; 4], CoreError> {
        let node = self
            .nodes
            .get(&node_id)
            .ok_or(CoreError::NodeNotFound(node_id))?;
        let (w, h) = node.size();
        let world = self.world_transform(node_id)?;
        Ok(corners_of_box(world, w, h))
    }

    fn point_in_node_box(&self, node_id: NodeId, parent_world: Affine, doc_pt: Point) -> bool {
        let Some(node) = self.nodes.get(&node_id) else {
            return false;
        };
        let (w, h) = node.size();
        let world = parent_world * node.local_affine();
        let local_pt = world.inverse() * doc_pt;
        Rect::new(0.0, 0.0, w, h).contains(local_pt)
    }

    fn subtree_contains_visible_hit(
        &self,
        node_id: NodeId,
        parent_world: Affine,
        doc_pt: Point,
    ) -> bool {
        let Some(node) = self.nodes.get(&node_id) else {
            return false;
        };
        if !node.is_visible() {
            return false;
        }
        let world = parent_world * node.local_affine();
        match node {
            Node::Rect(r) => {
                let local_pt = world.inverse() * doc_pt;
                r.local_rect().contains(local_pt)
            }
            Node::Frame(f) => {
                let local_pt = world.inverse() * doc_pt;
                let in_frame = f.local_rect().contains(local_pt);
                if f.clip_content && !in_frame {
                    return false;
                }
                if f.fill.is_some() && in_frame {
                    return true;
                }
                f.children
                    .iter()
                    .rev()
                    .any(|&child_id| self.subtree_contains_visible_hit(child_id, world, doc_pt))
            }
            Node::Group(g) => g
                .children
                .iter()
                .rev()
                .any(|&child_id| self.subtree_contains_visible_hit(child_id, world, doc_pt)),
            Node::Page(_) => false,
        }
    }

    /// Top-to-bottom hit test returning the outermost eligible (`visible && !locked`) child in
    /// `scope_id` (`Page`, `Frame`, or `Group`).
    #[must_use]
    pub fn hit_test_scope(&self, scope_id: NodeId, doc_x: f64, doc_y: f64) -> Option<NodeId> {
        let scope_node = self.nodes.get(&scope_id)?;
        let scope_world = self.world_transform(scope_id).ok()?;
        let children = scope_node.children()?;
        let doc_pt = Point::new(doc_x, doc_y);

        if let Node::Frame(frame) = scope_node
            && frame.clip_content
            && !frame.local_rect().contains(scope_world.inverse() * doc_pt)
        {
            return None;
        }

        for &child_id in children.iter().rev() {
            let Some(child) = self.nodes.get(&child_id) else {
                continue;
            };
            if !child.is_visible() || child.is_locked() {
                continue;
            }
            let hit = match child {
                Node::Rect(_) => self.point_in_node_box(child_id, scope_world, doc_pt),
                Node::Frame(_) | Node::Group(_) => {
                    self.subtree_contains_visible_hit(child_id, scope_world, doc_pt)
                }
                Node::Page(_) => false,
            };
            if hit {
                return Some(child_id);
            }
        }
        None
    }

    /// Performs top-to-bottom hit testing on the specified `page_id` in page coordinates.
    #[must_use]
    pub fn hit_test_page(&self, page_id: NodeId, doc_x: f64, doc_y: f64) -> Option<NodeId> {
        self.hit_test_scope(page_id, doc_x, doc_y)
    }

    /// Deepest-first hit test (`Ctrl/Cmd+Click`) returning the deepest eligible (`visible && !locked`)
    /// node under `(doc_x, doc_y)` inside `scope_id`.
    #[must_use]
    pub fn hit_test_deepest(&self, scope_id: NodeId, doc_x: f64, doc_y: f64) -> Option<NodeId> {
        let scope_node = self.nodes.get(&scope_id)?;
        let scope_world = self.world_transform(scope_id).ok()?;
        self.hit_test_deepest_in_world(scope_node, scope_world, Point::new(doc_x, doc_y))
    }

    /// Deduplicates `node_ids` and drops descendants whose ancestor is already present in `node_ids`.
    #[must_use]
    pub fn dedup_selected_roots(&self, node_ids: &[NodeId]) -> Vec<NodeId> {
        let set: HashSet<NodeId> = node_ids.iter().copied().collect();
        // For large selections, one derived parent map (built from the
        // authoritative child lists, discarded on return) replaces a
        // full-map parent scan per ancestor step. Measured crossover on
        // a 10k-node document is between 1 and 10 selected roots; the
        // scan path is retained below that threshold so small selections
        // on huge documents pay no map-build cost. Behavior is identical
        // on valid documents (unique ownership).
        let parents: Option<HashMap<NodeId, NodeId>> = if node_ids.len() > 16 {
            let mut map = HashMap::with_capacity(self.nodes.len());
            for (id, node) in &self.nodes {
                if let Some(children) = node.children() {
                    for &cid in children {
                        map.insert(cid, *id);
                    }
                }
            }
            Some(map)
        } else {
            None
        };
        let parent_of = |id: NodeId| match &parents {
            Some(map) => map.get(&id).copied(),
            None => self.parent_of(id),
        };
        let mut out = Vec::with_capacity(node_ids.len());
        let mut seen = HashSet::new();
        for &id in node_ids {
            if !seen.insert(id) {
                continue;
            }
            let mut ancestor = parent_of(id);
            let mut covered_by_ancestor = false;
            let mut visited = HashSet::new();
            while let Some(anc) = ancestor {
                if !visited.insert(anc) {
                    break;
                }
                if set.contains(&anc) {
                    covered_by_ancestor = true;
                    break;
                }
                ancestor = parent_of(anc);
            }
            if !covered_by_ancestor {
                out.push(id);
            }
        }
        out
    }

    /// Returns the parent-local pose of `node_id` for `Rect`, `Frame`, or `Group`.
    #[must_use]
    pub fn node_pose(&self, node_id: NodeId) -> Option<NodePose> {
        match self.nodes.get(&node_id)? {
            Node::Rect(r) => Some(NodePose {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
                rotation_deg: r.rotation_deg,
            }),
            Node::Frame(f) => Some(NodePose {
                x: f.x,
                y: f.y,
                width: f.width,
                height: f.height,
                rotation_deg: f.rotation_deg,
            }),
            Node::Group(g) => Some(NodePose {
                x: g.x,
                y: g.y,
                width: g.width,
                height: g.height,
                rotation_deg: g.rotation_deg,
            }),
            Node::Page(_) => None,
        }
    }

    /// Returns `true` if independent non-uniform `(sx, sy)` resize on `selection` would shear
    /// a rotated root or rotated group descendant.
    #[must_use]
    pub fn selection_requires_proportional_resize(&self, roots: &[NodeId]) -> bool {
        if roots.len() > 1 {
            for &id in roots {
                let Ok(world) = self.world_transform(id) else {
                    continue;
                };
                let [a, b, _, _, _, _] = world.as_coeffs();
                let world_rot = b.atan2(a).to_degrees();
                if !is_orthogonal_angle_deg(world_rot) {
                    return true;
                }
                if self.group_has_non_orthogonal_descendant(id) {
                    return true;
                }
            }
            return false;
        }
        if let Some(&id) = roots.first() {
            return self.group_has_non_orthogonal_descendant(id);
        }
        false
    }

    fn group_has_non_orthogonal_descendant(&self, node_id: NodeId) -> bool {
        if !matches!(self.nodes.get(&node_id), Some(Node::Group(_))) {
            return false;
        }
        self.container_has_non_orthogonal_descendant(node_id)
    }

    fn container_has_non_orthogonal_descendant(&self, node_id: NodeId) -> bool {
        let Some(children) = self.nodes.get(&node_id).and_then(Node::children) else {
            return false;
        };
        for &cid in children {
            let Some(child) = self.nodes.get(&cid) else {
                continue;
            };
            let rot = match child {
                Node::Rect(r) => r.rotation_deg,
                Node::Frame(f) => f.rotation_deg,
                Node::Group(g) => g.rotation_deg,
                Node::Page(_) => 0.0,
            };
            if !is_orthogonal_angle_deg(rot) {
                return true;
            }
            // Frames are traversed too: a rotated descendant inside a
            // frame inside the group still shears under non-proportional
            // group scaling (1.5b).
            if matches!(child, Node::Group(_) | Node::Frame(_))
                && self.container_has_non_orthogonal_descendant(cid)
            {
                return true;
            }
        }
        false
    }

    /// Returns all eligible (`visible && !locked`) children inside `scope_id` whose bounds
    /// intersect the page-space `marquee` rectangle.
    #[must_use]
    pub fn hit_test_marquee(&self, scope_id: NodeId, marquee: Rect) -> Vec<NodeId> {
        let norm_marquee = marquee.abs();
        let Some(scope_node) = self.nodes.get(&scope_id) else {
            return Vec::new();
        };
        let Ok(scope_world) = self.world_transform(scope_id) else {
            return Vec::new();
        };
        if let Node::Frame(frame) = scope_node
            && frame.clip_content
            && !box_intersects_aabb(scope_world, frame.width, frame.height, norm_marquee)
        {
            return Vec::new();
        }
        let Some(children) = scope_node.children() else {
            return Vec::new();
        };
        let mut hits = Vec::new();
        for &child_id in children {
            let Some(child) = self.nodes.get(&child_id) else {
                continue;
            };
            if !child.is_visible() || child.is_locked() {
                continue;
            }
            if self.subtree_intersects_marquee(child_id, scope_world, norm_marquee) {
                hits.push(child_id);
            }
        }
        hits
    }

    fn subtree_intersects_marquee(
        &self,
        node_id: NodeId,
        parent_world: Affine,
        marquee: Rect,
    ) -> bool {
        let Some(node) = self.nodes.get(&node_id) else {
            return false;
        };
        if !node.is_visible() {
            return false;
        }
        let world = parent_world * node.local_affine();
        match node {
            Node::Rect(r) => box_intersects_aabb(world, r.width, r.height, marquee),
            Node::Frame(f) => {
                if f.fill.is_some() || f.clip_content || f.children.is_empty() {
                    if f.clip_content && !box_intersects_aabb(world, f.width, f.height, marquee) {
                        return false;
                    }
                    if f.fill.is_some() && box_intersects_aabb(world, f.width, f.height, marquee) {
                        return true;
                    }
                    if f.children.is_empty() {
                        return box_intersects_aabb(world, f.width, f.height, marquee);
                    }
                }
                f.children
                    .iter()
                    .any(|&cid| self.subtree_intersects_marquee(cid, world, marquee))
            }
            Node::Group(g) => g
                .children
                .iter()
                .any(|&cid| self.subtree_intersects_marquee(cid, world, marquee)),
            Node::Page(_) => false,
        }
    }

    fn hit_test_deepest_in_world(
        &self,
        scope_node: &Node,
        scope_world: Affine,
        doc_pt: Point,
    ) -> Option<NodeId> {
        let children = scope_node.children()?;
        if let Node::Frame(frame) = scope_node
            && frame.clip_content
            && !frame.local_rect().contains(scope_world.inverse() * doc_pt)
        {
            return None;
        }
        for &child_id in children.iter().rev() {
            let Some(child) = self.nodes.get(&child_id) else {
                continue;
            };
            if !child.is_visible() || child.is_locked() {
                continue;
            }
            let child_world = scope_world * child.local_affine();
            match child {
                Node::Rect(r) => {
                    if r.local_rect().contains(child_world.inverse() * doc_pt) {
                        return Some(child_id);
                    }
                }
                Node::Frame(f) => {
                    let in_frame = f.local_rect().contains(child_world.inverse() * doc_pt);
                    if f.clip_content && !in_frame {
                        continue;
                    }
                    if let Some(deep) = self.hit_test_deepest_in_world(child, child_world, doc_pt) {
                        return Some(deep);
                    }
                    if f.fill.is_some() && in_frame {
                        return Some(child_id);
                    }
                }
                Node::Group(_) => {
                    if let Some(deep) = self.hit_test_deepest_in_world(child, child_world, doc_pt) {
                        return Some(deep);
                    }
                }
                Node::Page(_) => {}
            }
        }
        None
    }

    /// Returns `true` when `(doc_x, doc_y)` hits a visible portion of `node_id`.
    #[must_use]
    pub fn is_point_inside_visible_node(&self, node_id: NodeId, doc_x: f64, doc_y: f64) -> bool {
        let Ok(parent_world) = self.parent_world_transform(node_id) else {
            return false;
        };
        self.subtree_contains_visible_hit(node_id, parent_world, Point::new(doc_x, doc_y))
    }

    /// Samples the visible rendered surface color beneath `(doc_x, doc_y)` on `page_id`
    /// using local scene geometry and fills (pasteboard `#18181B`, page background, and visible
    /// clipped shapes/frames bottom-to-top).
    #[must_use]
    pub fn sample_surface_color_at(&self, page_id: NodeId, doc_x: f64, doc_y: f64) -> RgbaColor {
        const PASTEBOARD: RgbaColor = RgbaColor::rgb(24, 24, 27);
        let Ok(page) = self.page_node(page_id) else {
            return PASTEBOARD;
        };
        let doc_pt = Point::new(doc_x, doc_y);
        let mut color =
            if page.surface == PageSurface::Infinite || page.to_kurbo_rect().contains(doc_pt) {
                page.background.composite_over(PASTEBOARD)
            } else {
                PASTEBOARD
            };
        for &child_id in &page.children {
            self.composite_surface_color_at(child_id, Affine::IDENTITY, doc_pt, &mut color);
        }
        color
    }

    fn composite_surface_color_at(
        &self,
        node_id: NodeId,
        parent_world: Affine,
        doc_pt: Point,
        color: &mut RgbaColor,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        if !node.is_visible() {
            return;
        }
        let world = parent_world * node.local_affine();
        match node {
            Node::Rect(r) => {
                let local_pt = world.inverse() * doc_pt;
                if r.local_rect().contains(local_pt) {
                    *color = r.fill.composite_over(*color);
                }
            }
            Node::Frame(f) => {
                let local_pt = world.inverse() * doc_pt;
                let in_frame = f.local_rect().contains(local_pt);
                if f.clip_content && !in_frame {
                    return;
                }
                if in_frame && let Some(fill) = f.fill {
                    *color = fill.composite_over(*color);
                }
                for &child_id in &f.children {
                    self.composite_surface_color_at(child_id, world, doc_pt, color);
                }
            }
            Node::Group(g) => {
                for &child_id in &g.children {
                    self.composite_surface_color_at(child_id, world, doc_pt, color);
                }
            }
            Node::Page(_) => {}
        }
    }

    /// Returns the next default rectangle name (e.g. `Rectangle 1`, `Rectangle 2`).
    #[must_use]
    pub fn next_rectangle_name(&self) -> String {
        let count = self
            .nodes
            .values()
            .filter(|n| matches!(n, Node::Rect(_)))
            .count();
        format!("Rectangle {}", count + 1)
    }

    /// Returns the next default frame name (e.g. `Frame 1`, `Frame 2`).
    #[must_use]
    pub fn next_frame_name(&self) -> String {
        let count = self
            .nodes
            .values()
            .filter(|n| matches!(n, Node::Frame(_)))
            .count();
        format!("Frame {}", count + 1)
    }

    /// Returns the next default group name (e.g. `Group 1`, `Group 2`).
    #[must_use]
    pub fn next_group_name(&self) -> String {
        let count = self
            .nodes
            .values()
            .filter(|n| matches!(n, Node::Group(_)))
            .count();
        format!("Group {}", count + 1)
    }

    /// Returns the next default page name (e.g. `Page 2`, `Page 3`).
    #[must_use]
    pub fn next_page_name(&self) -> String {
        format!("Page {}", self.pages.len() + 1)
    }
}
