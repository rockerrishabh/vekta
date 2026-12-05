use std::collections::BTreeMap;

use kurbo::{Point, Rect};
use peniko::Color;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::CoreError;

/// Current schema version for serialized `Document` payloads.
pub const CURRENT_DOCUMENT_SCHEMA_VERSION: u32 = 1;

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
        let trimmed = input.trim().strip_prefix('#').unwrap_or(input.trim());
        match trimmed.len() {
            3 => {
                let bytes = trimmed.as_bytes();
                let parse_nib = |b: u8| -> Result<u8, CoreError> {
                    let pair = [b, b];
                    let s = std::str::from_utf8(&pair)
                        .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                    u8::from_str_radix(s, 16)
                        .map_err(|_| CoreError::InvalidColor(input.to_string()))
                };
                Ok(Self::rgb(
                    parse_nib(bytes[0])?,
                    parse_nib(bytes[1])?,
                    parse_nib(bytes[2])?,
                ))
            }
            6 => {
                let r = u8::from_str_radix(&trimmed[0..2], 16)
                    .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                let g = u8::from_str_radix(&trimmed[2..4], 16)
                    .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                let b = u8::from_str_radix(&trimmed[4..6], 16)
                    .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                Ok(Self::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&trimmed[0..2], 16)
                    .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                let g = u8::from_str_radix(&trimmed[2..4], 16)
                    .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                let b = u8::from_str_radix(&trimmed[4..6], 16)
                    .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                let a = u8::from_str_radix(&trimmed[6..8], 16)
                    .map_err(|_| CoreError::InvalidColor(input.to_string()))?;
                Ok(Self::rgba(r, g, b, a))
            }
            _ => Err(CoreError::InvalidColor(input.to_string())),
        }
    }
}

/// A top-level page artboard in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageNode {
    pub id: NodeId,
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub background: RgbaColor,
    /// Ordered bottom-to-top child node IDs on this page.
    pub children: Vec<NodeId>,
}

impl PageNode {
    #[must_use]
    pub fn to_kurbo_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }
}

/// An axis-aligned rectangle node in document coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RectNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub fill: RgbaColor,
}

impl RectNode {
    #[must_use]
    pub fn to_kurbo_rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.x + self.width, self.y + self.height)
    }

    #[must_use]
    pub fn contains_point(&self, px: f64, py: f64) -> bool {
        self.to_kurbo_rect().contains(Point::new(px, py))
    }
}

/// Scene graph node variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    Page(PageNode),
    Rect(RectNode),
}

impl Node {
    #[must_use]
    pub fn id(&self) -> NodeId {
        match self {
            Self::Page(p) => p.id,
            Self::Rect(r) => r.id,
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Page(p) => &p.name,
            Self::Rect(r) => &r.name,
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
    pub active_page: NodeId,
    pub pages: Vec<NodeId>,
    pub nodes: BTreeMap<NodeId, Node>,
}

impl Document {
    pub const DEFAULT_PAGE_WIDTH: f64 = 1440.0;
    pub const DEFAULT_PAGE_HEIGHT: f64 = 900.0;

    /// Creates a new blank document with one default 1440x900 white `Page 1`.
    #[must_use]
    pub fn new_default(title: impl Into<String>) -> Self {
        let page_id = NodeId::new();
        let page = PageNode {
            id: page_id,
            name: "Page 1".to_string(),
            width: Self::DEFAULT_PAGE_WIDTH,
            height: Self::DEFAULT_PAGE_HEIGHT,
            background: RgbaColor::WHITE,
            children: Vec::new(),
        };
        let mut nodes = BTreeMap::new();
        nodes.insert(page_id, Node::Page(page));
        Self {
            schema_version: CURRENT_DOCUMENT_SCHEMA_VERSION,
            id: DocumentId::new(),
            title: title.into(),
            revision: 0,
            active_page: page_id,
            pages: vec![page_id],
            nodes,
        }
    }

    /// Returns the active page node.
    pub fn active_page_node(&self) -> Result<&PageNode, CoreError> {
        match self.nodes.get(&self.active_page) {
            Some(Node::Page(page)) => Ok(page),
            Some(_) => Err(CoreError::NotAPage(self.active_page)),
            None => Err(CoreError::NodeNotFound(self.active_page)),
        }
    }

    /// Performs top-to-bottom hit testing on the active page in document coordinates.
    #[must_use]
    pub fn hit_test_active_page(&self, doc_x: f64, doc_y: f64) -> Option<NodeId> {
        let page = self.active_page_node().ok()?;
        for &child_id in page.children.iter().rev() {
            if let Some(Node::Rect(rect)) = self.nodes.get(&child_id)
                && rect.contains_point(doc_x, doc_y)
            {
                return Some(child_id);
            }
        }
        None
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

    /// Finds the parent page ID containing `node_id`.
    #[must_use]
    pub fn parent_page_of(&self, node_id: NodeId) -> Option<NodeId> {
        for &page_id in &self.pages {
            if let Some(Node::Page(page)) = self.nodes.get(&page_id)
                && page.children.contains(&node_id)
            {
                return Some(page_id);
            }
        }
        None
    }
}
