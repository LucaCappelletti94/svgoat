//! Generic assets and animations every registry starts with.

pub mod assets;
pub mod composites;
pub mod connect;
pub mod indicators;
pub mod motions;
pub mod process;
pub mod timed;

use crate::registry::Registry;
use crate::time::Easing;
use crate::xml::Element;

const GLIDE: Easing = Easing::CubicBezier(0.65, 0.0, 0.35, 1.0);
const ARRIVE: Easing = Easing::CubicBezier(0.22, 1.0, 0.36, 1.0);
const SWAY: Easing = Easing::CubicBezier(0.37, 0.0, 0.63, 1.0);

/// Retains a part and definitions, optionally removing its ancestors' identifiers.
fn retain_part(element: &mut Element, identifier: &str, remove_ancestor_ids: bool) {
    if element.id() == Some(identifier) || element.name == "defs" {
        return;
    }
    element.children.retain(|node| {
        matches!(node, crate::xml::Node::Element(child)
            if child.name == "defs" || child.find(identifier).is_some())
    });
    if remove_ancestor_ids {
        element.remove("id");
    }
    for child in element.elements_mut() {
        retain_part(child, identifier, remove_ancestor_ids);
    }
}

/// Registers the standard library.
pub fn register(registry: &mut Registry) {
    assets::register(registry);
    motions::register(registry);
    process::register(registry);
    timed::register(registry);
    indicators::register(registry);
    connect::register(registry);
    composites::register(registry);
}
