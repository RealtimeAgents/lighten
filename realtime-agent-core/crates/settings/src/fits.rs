//! Whether the models a session names can do what they are named for.

use std::collections::HashMap;

use ra_core::Config;
use ra_model::Provider;

pub(super) fn check<'a>(
    config: &Config,
    models: impl Iterator<Item = (&'a str, Provider)>,
) -> Result<(), String> {
    let mut available = HashMap::new();
    available.extend(models);
    let accepts = |name: &str, live: bool, evidence: bool| -> Result<(), String> {
        match available.get(name) {
            None => Err(format!("no configured model named {name}")),
            Some(p) if p.is_live() != live => Err(format!("model {name} cannot serve this mode")),
            Some(p) if evidence && !p.answers() => {
                Err(format!("model {name} does not return structured evidence"))
            }
            _ => Ok(()),
        }
    };
    for a in &config.agents {
        if let Some(model) = a.model_name() {
            accepts(model, a.live.is_some(), false)?;
        }
        if let Some(hedge) = &a.hedge {
            accepts(&hedge.model, false, false)?;
        }
        if let Some(model) = a.done_check.as_ref().and_then(|c| c.model.as_ref()) {
            accepts(model, false, true)?;
        }
    }
    for name in config.asked() {
        accepts(&name, false, true)?;
    }
    if let Some(plan) = &config.checks {
        for name in plan.models() {
            accepts(name, false, true)?;
        }
        for a in &config.agents {
            if plan
                .bindings
                .values()
                .flat_map(|b| &b.targets)
                .any(|p| p.strip_prefix("agent:") == Some(a.name.as_str()))
            {
                accepts(&a.model, false, true)?;
            }
        }
    }
    Ok(())
}
