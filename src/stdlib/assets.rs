//! Standard reusable drawings.

use crate::{Registry, SvgAsset};

/// Registers the embedded standard assets.
///
/// # Panics
/// Panics if an embedded asset is malformed.
pub fn register(registry: &mut Registry) {
    for (name, source) in [
        ("tube", include_str!("../../assets/tube.svg")),
        ("vial", include_str!("../../assets/vial.svg")),
        ("bottle", include_str!("../../assets/bottle.svg")),
        ("beaker", include_str!("../../assets/beaker.svg")),
        ("box", include_str!("../../assets/box.svg")),
        ("screw-cap", include_str!("../../assets/screw-cap.svg")),
        ("vented-cap", include_str!("../../assets/vented-cap.svg")),
        ("plug-lid", include_str!("../../assets/plug-lid.svg")),
        ("pipette", include_str!("../../assets/pipette.svg")),
        ("dispenser", include_str!("../../assets/dispenser.svg")),
        ("rotor", include_str!("../../assets/rotor.svg")),
        ("surface", include_str!("../../assets/surface.svg")),
        ("lcd", include_str!("../../assets/lcd.svg")),
        ("tag", include_str!("../../assets/tag.svg")),
        ("dial", include_str!("../../assets/dial.svg")),
        ("qr-label", include_str!("../../assets/qr-label.svg")),
        (
            "barcode-label",
            include_str!("../../assets/barcode-label.svg"),
        ),
        (
            "data-matrix-label",
            include_str!("../../assets/data-matrix-label.svg"),
        ),
        ("scan-line", include_str!("../../assets/scan-line.svg")),
        (
            "scan-bracket",
            include_str!("../../assets/scan-bracket.svg"),
        ),
        ("glint", include_str!("../../assets/glint.svg")),
        ("photo-card", include_str!("../../assets/photo-card.svg")),
        ("drop", include_str!("../../assets/drop.svg")),
        ("tissue", include_str!("../../assets/tissue.svg")),
        ("scalpel", include_str!("../../assets/scalpel.svg")),
        ("phone", include_str!("../../assets/phone.svg")),
        ("hand", include_str!("../../assets/hand.svg")),
        ("arrow", include_str!("../../assets/arrow.svg")),
        ("loop-arrow", include_str!("../../assets/loop-arrow.svg")),
        ("person", include_str!("../../assets/person.svg")),
    ] {
        registry.register_asset(
            name,
            SvgAsset::parse(source).expect("embedded standard asset must parse"),
        );
    }
}
