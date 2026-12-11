//! Vessel drawings shared by flow and settling tests.

/// Fixture for transfers through a narrow mouth.
pub const FLASK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 80"><defs><clipPath id="inner"><path d="M14 0H26V20L40 26V80H0V26L14 20Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="2" width="40" height="78" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="20" cy="80" r="1"/><circle id="anchor-mouth" cx="20" cy="2" r="1"/><circle id="anchor-pivot" cx="20" cy="50" r="1"/><circle id="anchor-pivot-liquid" cx="20" cy="80" r="1"/></svg>"#;

/// Fixture for receiving transferred liquid.
pub const TUB: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 40"><defs><clipPath id="inner"><path d="M0 0H60V40H0Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="2" width="60" height="38" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="30" cy="40" r="1"/><circle id="anchor-mouth" cx="30" cy="2" r="1"/><circle id="anchor-pivot-liquid" cx="30" cy="40" r="1"/></svg>"#;

/// Fixture for dispensing liquid at a tip.
pub const DROPPER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 60"><defs><clipPath id="inner"><path d="M0 0H10V50L6 60H4L0 50Z"/></clipPath></defs><g clip-path="url(#inner)"><g id="part-liquid"><rect x="0" y="0" width="10" height="60" fill="slot:liquid"/></g></g><circle id="anchor-origin" cx="5" cy="60" r="1"/><circle id="anchor-tip" cx="5" cy="60" r="1"/><circle id="anchor-pivot-liquid" cx="5" cy="60" r="1"/></svg>"#;
