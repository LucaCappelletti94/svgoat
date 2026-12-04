//! Standard composites: an act, the `done` check on what the act changed, and a hold.

use crate::composite::{Composite, CompositeStep};
use crate::params::Params;
use crate::registry::Registry;

/// Registers `seal`, `photograph`, `cool` and `confirm`.
pub fn register(registry: &mut Registry) {
    let checked = |roles: &[&str], act: CompositeStep, changed: &str| Composite {
        roles: names(roles),
        beats: 4.0,
        params: Params::new(),
        steps: vec![act, step("done", &[changed], 2.0, 3.0)],
    };
    let seal = checked(
        &["container", "closure"],
        step("cap-on", &["closure"], 0.0, 2.0),
        "container",
    );
    let photograph = checked(
        &["camera", "subject"],
        step("snap", &["subject"], 0.0, 2.0),
        "subject",
    );
    let mut cool = checked(
        &["container"],
        CompositeStep {
            params: Params::new().with("intensity", "param:intensity"),
            ..step("cold", &["container"], 0.0, 2.0)
        },
        "container",
    );
    cool.params = Params::new().with("intensity", 1.0);
    let confirm = Composite {
        roles: names(&["target"]),
        beats: 2.0,
        params: Params::new(),
        steps: vec![step("done", &["target"], 0.0, 1.0)],
    };
    registry
        .register_composite("seal", seal)
        .register_composite("photograph", photograph)
        .register_composite("cool", cool)
        .register_composite("confirm", confirm);
}

fn names(roles: &[&str]) -> Vec<String> {
    roles.iter().map(|&role| role.to_owned()).collect()
}

/// Inner step `animation` on `roles` from beat `start` to beat `end`, without params.
fn step(animation: &str, roles: &[&str], start: f64, end: f64) -> CompositeStep {
    CompositeStep {
        animation: animation.to_owned(),
        roles: names(roles),
        params: Params::new(),
        start,
        end,
    }
}
