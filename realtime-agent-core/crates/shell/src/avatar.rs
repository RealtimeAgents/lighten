//! What the figure's page is told when it asks for its beginning (docs/code/bridge.md, "The avatar"). When the
//! figure is there and where it stands is the overlay's to say ([`crate::overlay`]).

use serde_json::{Value, json};

use crate::overlay::Page;

/// The bubbles of its menu, in order, as the configuration writes them.
pub fn bubbles(config: &Value) -> Vec<Value> {
    let items = config["appearance"]["bubbles"].as_array().cloned();
    items.unwrap_or_else(|| {
        let usual = ["talk", "live", "persistent", "menu"];
        usual.map(Value::from).into()
    })
}

/// `avatar.ready`; `keys` are the hot keys that do what Type, Talk and Stop do.
pub fn ready(page: &Page, bubbles: &[Value], keys: Value) -> Value {
    let items = bubbles.iter().map(|item| match item.as_str() {
        Some(name) => json!({"name": name}),
        None => json!({"name": "task", "label": item["label"], "task": item["task"]}),
    });
    json!({
        "model": null,
        "expressions": [],
        "width": page.width,
        "height": page.height,
        "margin": page.side,
        "keys": keys,
        "items": items.collect::<Vec<_>>(),
    })
}
