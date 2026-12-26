//! What is in the page: its controls as Chrome's accessibility tree has them, each at its place as
//! the page is laid out, and what lies under a point or has the keyboard.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use ra_protocol::{Element, ElementRole, Point, Rect, Surface};
use ra_shell::controls::{Call, Controls, Miss, Value as Holds};
use ra_shell::elements::{Kind, Node, Skip, Table, in_sight, name, tell_apart, value};
use ra_shell::landing::WindowAt;
use ra_shell::place::{middle, shared};
use ra_shell::reading::{Read, Spot, WindowReader};
use ra_shell::risk::{Control, Under};
use ra_shell::session::ReadPage;
use serde_json::{Value, json};

use crate::chrome::{Tab, Window};
use crate::{APP, PID, host};

/// How long the page may take over one question about it.
const ANSWER: Duration = Duration::from_millis(1500);

/// The core's role for one of the accessibility tree's, if it is a control's.
fn role(node: &Value) -> Option<ElementRole> {
    use ElementRole as R;
    let has = |name: &str| property(node, name).is_some_and(|value| value != "false");
    Some(match node["role"]["value"].as_str()? {
        "button" if has("hasPopup") => R::MenuButton,
        "button" => R::Button,
        "link" => R::Link,
        "textbox" if property(node, "multiline").as_deref() == Some("true") => R::TextArea,
        "textbox" => R::TextField,
        "searchbox" => R::SearchField,
        "combobox" if has("editable") => R::ComboBox,
        "combobox" => R::PopUpButton,
        "checkbox" => R::Checkbox,
        "switch" => R::Switch,
        "radio" => R::RadioButton,
        "tab" => R::Tab,
        "menuitem" | "menuitemcheckbox" | "menuitemradio" => R::MenuItem,
        "option" | "treeitem" => R::Row,
        "slider" => R::Slider,
        "spinbutton" => R::Stepper,
        "DisclosureTriangle" | "DisclosureTriangleGrouped" => R::DisclosureTriangle,
        _ => return None,
    })
}

fn property(node: &Value, name: &str) -> Option<String> {
    let all = node["properties"].as_array()?;
    let found = all.iter().find(|one| one["name"] == name)?;
    Some(match &found["value"]["value"] {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    })
}

fn is_true(node: &Value, name: &str) -> bool {
    property(node, name).is_some_and(|value| value == "true")
}

fn on(is: bool) -> Option<String> {
    Some(if is { "on" } else { "off" }.into())
}

/// The value a model reads of a control; never a password's.
fn holds(node: &Value, role: ElementRole) -> Option<String> {
    use ElementRole as R;
    let text = match &node["value"]["value"] {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        number => number.to_string(),
    };
    match role {
        R::Checkbox | R::Switch => match property(node, "checked").as_deref() {
            Some("mixed") => Some("mixed".into()),
            checked => on(checked == Some("true")),
        },
        R::RadioButton => on(is_true(node, "checked")),
        R::Tab => on(is_true(node, "selected")),
        R::Row if property(node, "selected").is_some() => on(is_true(node, "selected")),
        R::Slider | R::Stepper => Some(text),
        R::TextField | R::SearchField | R::TextArea | R::ComboBox | R::PopUpButton => value(&text),
        _ => None,
    }
}

/// How a node of the page is laid out.
#[derive(Debug, Clone, Copy)]
struct Laid {
    rect: Rect,
    /// What of the page shows its parts: the areas of what scrolls or cuts around it.
    clip: Option<Rect>,
}

/// One document as it is laid out, its nodes by the numbers the accessibility tree knows them by.
struct Layout {
    session: String,
    frame: String,
    nodes: HashMap<i64, Laid>,
    passwords: Vec<i64>,
    /// Every node, also one that is not laid out, each after the one it is in.
    tree: Vec<InPage>,
}

struct InPage {
    id: i64,
    around: Option<usize>,
    /// What stands under it is named by it, also once it is scrolled out of sight.
    heading: bool,
}

/// How many nodes the accessibility tree is read of in the time that one takes which is asked for by
/// itself (Chrome 156: 0.035 ms and 0.2 ms).
const ONE_BY_ONE: usize = 6;

impl Layout {
    /// The nodes that show in `visible`, the headings, and all that these are in, by their places in
    /// [`Self::tree`]. `None` where they are so many that the whole page is read sooner.
    fn showing(&self, visible: &Rect) -> Option<Vec<usize>> {
        let mut shows: Vec<bool> = (self.tree.iter())
            .map(|node| {
                let seen = self.nodes.get(&node.id).and_then(|laid| {
                    let part = shared(&laid.clip?, &laid.rect)?;
                    shared(&part, visible)
                });
                node.heading || seen.is_some()
            })
            .collect();
        for at in (0..self.tree.len()).rev() {
            if let Some(around) = self.tree[at].around.filter(|_| shows[at]) {
                shows[around] = true;
            }
        }
        let showing: Vec<_> = (0..shows.len()).filter(|at| shows[*at]).collect();
        (showing.len() * ONE_BY_ONE < shows.len()).then_some(showing)
    }
}

/// The accessibility tree of a document, or the part of it that shows.
struct Tree {
    nodes: Vec<Value>,
    /// What is in each, in its order.
    inside: Vec<Vec<usize>>,
    root: Option<usize>,
}

impl Tree {
    fn whole(nodes: Vec<Value>) -> Self {
        let ids: HashMap<&str, usize> = (nodes.iter().enumerate())
            .filter_map(|(at, node)| Some((node["nodeId"].as_str()?, at)))
            .collect();
        let inside = nodes.iter().map(|node| {
            let children = node["childIds"].as_array().into_iter().flatten();
            let children = children.filter_map(|id| ids.get(id.as_str()?).copied());
            children.collect()
        });
        Self {
            inside: inside.collect(),
            root: nodes.iter().position(|node| node["parentId"].is_null()),
            nodes,
        }
    }

    /// From nodes that were asked for one by one, each with its place in the page's own tree. One
    /// whose parent is not among them, as it is no node of the page, is in what the page has it in.
    fn of(nodes: Vec<(usize, Value)>, page: &[InPage]) -> Self {
        let ids: HashMap<&str, usize> = (nodes.iter().enumerate())
            .filter_map(|(at, (_, node))| Some((node["nodeId"].as_str()?, at)))
            .collect();
        let places: HashMap<usize, usize> = (nodes.iter().enumerate())
            .map(|(at, (place, _))| (*place, at))
            .collect();
        let mut inside = vec![Vec::new(); nodes.len()];
        let mut root = None;
        for (at, (place, node)) in nodes.iter().enumerate() {
            let parent = node["parentId"]
                .as_str()
                .and_then(|id| ids.get(id).copied());
            let mut around = page[*place].around;
            let mut parent = parent.filter(|parent| *parent != at);
            while let Some(place) = around.filter(|_| parent.is_none()) {
                parent = places.get(&place).copied();
                around = page[place].around;
            }
            match parent {
                Some(parent) => inside[parent].push(at),
                None => root = root.or(Some(at)),
            }
        }
        Self {
            nodes: nodes.into_iter().map(|(_, node)| node).collect(),
            inside,
            root,
        }
    }
}

const EMPTY: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
};

fn text_of(strings: &Value, at: &Value) -> String {
    let at = at.as_i64().and_then(|at| usize::try_from(at).ok());
    let text = at.and_then(|at| strings[at].as_str());
    text.unwrap_or_default().into()
}

/// The documents of a session's page or frame, whose own is at `origin` and shows in `clip`.
fn layouts(snapshot: &Value, session: &str, origin: Point, clip: Rect) -> Vec<Layout> {
    let strings = &snapshot["strings"];
    let mut found = Vec::new();
    // Where each document's own top left corner is, once the frame around it was read.
    let mut placed = HashMap::from([(0, (origin, clip))]);
    let documents = snapshot["documents"].as_array();
    for (index, document) in documents.into_iter().flatten().enumerate() {
        let Some((corner, outer)) = placed.get(&(index as i64)).copied() else {
            continue;
        };
        let scrolled = [
            document["scrollOffsetX"].as_f64().unwrap_or_default(),
            document["scrollOffsetY"].as_f64().unwrap_or_default(),
        ];
        let nodes = &document["nodes"];
        let count = nodes["backendNodeId"].as_array().map_or(0, Vec::len);
        let mut own: Vec<Option<(Rect, [String; 2])>> = vec![None; count];
        let layout = &document["layout"];
        let all = layout["nodeIndex"].as_array().into_iter().flatten();
        for (at, node) in all.enumerate() {
            let bounds: Vec<f64> = (layout["bounds"][at].as_array().into_iter().flatten())
                .filter_map(Value::as_f64)
                .collect();
            let (Some(node), [x, y, w, h]) = (node.as_u64(), bounds.as_slice()) else {
                continue;
            };
            let rect = Rect {
                x: corner[0] + x - scrolled[0],
                y: corner[1] + y - scrolled[1],
                w: *w,
                h: *h,
            };
            let style = |nth: usize| text_of(strings, &layout["styles"][at][nth]);
            own[node as usize].get_or_insert((rect, [style(0), style(1)]));
        }
        let mut frames = HashMap::new();
        let content = &nodes["contentDocumentIndex"];
        let inner = content["index"].as_array().into_iter().flatten();
        for (node, document) in inner.zip(content["value"].as_array().into_iter().flatten()) {
            if let (Some(node), Some(document)) = (node.as_u64(), document.as_i64()) {
                frames.insert(node as usize, document);
            }
        }
        let mut clips: Vec<Option<Rect>> = Vec::with_capacity(count);
        let mut made = Layout {
            session: session.into(),
            frame: text_of(strings, &document["frameId"]),
            nodes: HashMap::with_capacity(count),
            passwords: Vec::new(),
            tree: Vec::with_capacity(count),
        };
        for node in 0..count {
            let parent = nodes["parentIndex"][node].as_i64().unwrap_or(-1);
            let parent = usize::try_from(parent).ok();
            let above = match parent {
                Some(parent) => clips[parent],
                None => Some(outer),
            };
            let called = text_of(strings, &nodes["nodeName"][node]);
            made.tree.push(InPage {
                id: nodes["backendNodeId"][node].as_i64().unwrap_or_default(),
                around: parent,
                heading: matches!(&called[..], "H1" | "H2" | "H3" | "H4" | "H5" | "H6"),
            });
            let mut inside = above;
            if let Some((rect, [overflow, position])) = &own[node] {
                let above = match position.as_str() {
                    "fixed" => Some(outer),
                    _ => above,
                };
                inside = above;
                // What shows past the edges of the page's own body is the page's to scroll.
                let is_page = called == "HTML" || called == "BODY";
                if overflow != "visible" && !overflow.is_empty() && !is_page {
                    inside = above.and_then(|above| shared(&above, rect));
                }
                let id = nodes["backendNodeId"][node].as_i64().unwrap_or_default();
                let laid = Laid {
                    rect: *rect,
                    clip: above,
                };
                made.nodes.insert(id, laid);
                if let Some(document) = frames.get(&node) {
                    let shows = above.and_then(|above| shared(&above, rect));
                    placed.insert(*document, ([rect.x, rect.y], shows.unwrap_or(EMPTY)));
                }
                let attributes = nodes["attributes"][node].as_array();
                let pairs = attributes.into_iter().flatten().collect::<Vec<_>>();
                let is_password = pairs.as_chunks().0.iter().any(|[name, value]| {
                    text_of(strings, name) == "type"
                        && text_of(strings, value).eq_ignore_ascii_case("password")
                });
                if is_password && called == "INPUT" {
                    made.passwords.push(id);
                }
            }
            clips.push(inside);
        }
        found.push(made);
    }
    found
}

/// What the page says of itself, for one question about it at a time.
pub struct Reader(pub Arc<Window>);

/// A control and which node of which session's it is.
struct Found {
    items: Vec<Element>,
    ids: Vec<(String, i64)>,
    secure: Vec<Rect>,
    truncated: bool,
}

/// The innermost of what has the keyboard, through the frames of the page's own site.
const DEEPEST: &str = "(() => { let one = document.activeElement; while (one && \
    (one.shadowRoot?.activeElement || (one.contentDocument && \
    one.contentDocument.activeElement))) one = one.shadowRoot?.activeElement || \
    one.contentDocument.activeElement; return one; })()";

impl Reader {
    fn ask(&self, session: &str, method: &str, params: Value) -> Result<Value, Skip> {
        let asked = self.0.ask_of(session, method, params, ANSWER);
        asked.map_err(|_| Skip::Unreadable)
    }

    fn tab(&self) -> Result<Arc<Tab>, Skip> {
        self.0.tab().map_err(|_| Skip::NoWindow)
    }

    /// Every document of the page, those of frames in a process of their own too.
    fn laid_out(&self, tab: &Tab) -> Result<Vec<Layout>, Skip> {
        let [w, h] = self.0.size().map(f64::from);
        let page = Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        };
        let take = |session: &str, origin, clip| {
            let what = json!({"computedStyles": ["overflow-y", "position"]});
            let snapshot = self.ask(session, "DOMSnapshot.captureSnapshot", what)?;
            Ok(layouts(&snapshot, session, origin, clip))
        };
        let mut all = take(&tab.session, [0.0, 0.0], page)?;
        let mut left = tab.frames();
        // A frame is placed by the one it is in, which may be such a one itself.
        while !left.is_empty() {
            let mut placed = Vec::new();
            for (frame, session) in &left {
                for around in &all {
                    let owner = json!({"frameId": frame});
                    let owner = self.ask(&around.session, "DOM.getFrameOwner", owner);
                    let id = owner.ok().and_then(|owner| owner["backendNodeId"].as_i64());
                    let laid = id.and_then(|id| around.nodes.get(&id));
                    if let Some(laid) = laid {
                        let shows = laid.clip.and_then(|clip| shared(&clip, &laid.rect));
                        let origin = [laid.rect.x, laid.rect.y];
                        placed.push((frame.clone(), session.clone(), origin, shows));
                        break;
                    }
                }
            }
            if placed.is_empty() {
                break;
            }
            for (frame, session, origin, shows) in placed {
                left.remove(&frame);
                // One that is gone meanwhile has nothing to show.
                all.extend(take(&session, origin, shows.unwrap_or(EMPTY)).unwrap_or_default());
            }
        }
        Ok(all)
    }

    /// What the accessibility tree has of a document: of all of it, or for what shows only of that,
    /// since a long page takes seconds.
    fn tree(&self, layout: &Layout, what: &Read) -> Result<Tree, Skip> {
        let showing = match what.out_of_sight {
            true => None,
            false => layout.showing(&what.visible),
        };
        let Some(showing) = showing else {
            let of = json!({"frameId": layout.frame});
            let mut tree = self.ask(&layout.session, "Accessibility.getFullAXTree", of)?;
            return Ok(Tree::whole(match tree["nodes"].take() {
                Value::Array(nodes) => nodes,
                _ => Vec::new(),
            }));
        };
        let each = showing.iter().map(|at| {
            let id = layout.tree[*at].id;
            json!({"backendNodeId": id, "fetchRelatives": false})
        });
        let method = "Accessibility.getPartialAXTree";
        let answers = self.0.ask_each_of(&layout.session, method, each, ANSWER);
        let nodes = showing.iter().zip(answers).filter_map(|(at, answer)| {
            // One that is gone meanwhile shows nothing.
            let node = answer.ok()?["nodes"].get_mut(0)?.take();
            Some((*at, node))
        });
        Ok(Tree::of(nodes.collect(), &layout.tree))
    }

    fn controls(&self, tab: &Tab, what: &Read, goes_on: &dyn Fn() -> bool) -> Result<Found, Skip> {
        let mut found = Found {
            items: Vec::new(),
            ids: Vec::new(),
            secure: Vec::new(),
            truncated: false,
        };
        let mut nodes: Vec<Node> = Vec::new();
        for layout in self.laid_out(tab)? {
            for id in &layout.passwords {
                found
                    .secure
                    .extend(layout.nodes.get(id).map(|laid| laid.rect));
            }
            if !goes_on() {
                found.truncated = true;
                break;
            }
            let Ok(tree) = self.tree(&layout, what) else {
                continue;
            };
            // In the tree's order, each with the nearest around it that is one of the page's own.
            let mut next: Vec<(usize, Option<usize>)> =
                tree.root.map(|root| (root, None)).into_iter().collect();
            while let Some((at, mut around)) = next.pop() {
                let node = &tree.nodes[at];
                let mut inside = true;
                if node["ignored"] != true {
                    let id = node["backendDOMNodeId"].as_i64().unwrap_or_default();
                    let role = match layout.passwords.contains(&id) {
                        true => Some(ElementRole::PasswordField),
                        false => role(node),
                    };
                    let called = name(node["name"]["value"].as_str().unwrap_or_default());
                    let kind = match node["role"]["value"].as_str() {
                        Some("heading") => Kind::Heading,
                        Some("StaticText") => Kind::Text,
                        _ => Kind::Other,
                    };
                    // A text's parts are its lines.
                    inside = kind != Kind::Text;
                    let mut control = None;
                    let laid = role.and_then(|role| Some((role, layout.nodes.get(&id)?)));
                    if let Some((role, laid)) = laid.filter(|(_, laid)| laid.rect.w > 0.0) {
                        let areas = [laid.clip.unwrap_or(EMPTY), what.visible];
                        let seen = in_sight(&laid.rect, &areas);
                        if (seen || what.out_of_sight) && found.items.len() < what.controls {
                            control = Some(found.items.len());
                            found.ids.push((layout.session.clone(), id));
                            found.items.push(Element {
                                role,
                                name: called.clone(),
                                within: None,
                                value: holds(node, role),
                                enabled: !is_true(node, "disabled"),
                                rect: laid.rect,
                                out_of_sight: !seen,
                            });
                        } else if seen {
                            found.truncated = true;
                        }
                    }
                    nodes.push(Node {
                        parent: around,
                        role,
                        kind,
                        name: called,
                        control,
                    });
                    around = Some(nodes.len() - 1);
                }
                if inside {
                    let children = tree.inside[at].iter().rev();
                    next.extend(children.map(|child| (*child, around)));
                }
            }
        }
        tell_apart(&mut found.items, &nodes);
        Ok(found)
    }

    /// The node at `point`, down to the frame it is in: its session and its number.
    fn node_at(&self, point: Point) -> Result<(String, i64), Skip> {
        let tab = self.tab()?;
        let mut session = tab.session.clone();
        let mut at = point;
        loop {
            let where_to = json!({
                "x": at[0].floor(), "y": at[1].floor(), "ignorePointerEventsNone": true,
            });
            let node = self.ask(&session, "DOM.getNodeForLocation", where_to)?;
            let id = node["backendNodeId"].as_i64().ok_or(Skip::Unreadable)?;
            let Some(inner) = self.inner(&tab, &session, id)? else {
                return Ok((session, id));
            };
            let corner = self.corner(&session, id)?;
            at = [at[0] - corner[0], at[1] - corner[1]];
            session = inner;
        }
    }

    /// The session of the frame that the node is, when it is one in a process of its own.
    fn inner(&self, tab: &Tab, session: &str, id: i64) -> Result<Option<String>, Skip> {
        let frames = tab.frames();
        if frames.is_empty() {
            return Ok(None);
        }
        let of = json!({"backendNodeId": id});
        let node = self.ask(session, "DOM.describeNode", of)?;
        let frame = node["node"]["frameId"].as_str();
        let is_frame = node["node"]["nodeName"] == "IFRAME";
        let inner = frame
            .filter(|_| is_frame)
            .and_then(|frame| frames.get(frame));
        Ok(inner.cloned())
    }

    fn corner(&self, session: &str, id: i64) -> Result<Point, Skip> {
        let of = json!({"backendNodeId": id});
        let shape = self.ask(session, "DOM.getBoxModel", of)?;
        let corner = &shape["model"]["content"];
        let at = |nth: usize| corner[nth].as_f64().unwrap_or_default();
        Ok([at(0), at(1)])
    }

    /// The control a node is or is in, or what it is itself when it is in none.
    fn around(&self, session: &str, id: i64) -> Result<Control, Skip> {
        let app = host(&self.tab()?.url()).into();
        let bare = Control {
            app,
            app_id: Some(APP.into()),
            ..Control::default()
        };
        let password = json!({"backendNodeId": id});
        let described = self.ask(session, "DOM.describeNode", password)?;
        let attributes = described["node"]["attributes"].as_array();
        let attributes: Vec<&Value> = attributes.into_iter().flatten().collect();
        let is_password = described["node"]["nodeName"] == "INPUT"
            && attributes.as_chunks().0.iter().any(|[name, value]| {
                let kind = value.as_str().unwrap_or_default();
                **name == "type" && kind.eq_ignore_ascii_case("password")
            });
        let of = json!({"backendNodeId": id, "fetchRelatives": true});
        let tree = self.ask(session, "Accessibility.getPartialAXTree", of)?;
        let all = tree["nodes"].as_array().map_or(&[][..], Vec::as_slice);
        // The node itself is first, and those around it are named by their children.
        let mut at = all.first();
        while let Some(node) = at {
            let role = match is_password {
                true => Some(ElementRole::PasswordField),
                false => role(node),
            };
            if let Some(role) = role.filter(|_| node["ignored"] != true || is_password) {
                return Ok(Control {
                    role: Some(role),
                    name: node["name"]["value"].as_str().unwrap_or_default().into(),
                    ..bare
                });
            }
            let parent = &node["parentId"];
            at = match parent.is_null() {
                true => None,
                false => all.iter().find(|other| other["nodeId"] == *parent),
            };
        }
        Ok(bare)
    }

    /// The node that has the keyboard, and what is written in it.
    fn focused(&self, tab: &Tab) -> Result<Option<(String, i64, String)>, Skip> {
        let mut session = tab.session.clone();
        loop {
            let asked = json!({"expression": DEEPEST});
            let found = self.ask(&session, "Runtime.evaluate", asked)?;
            let Some(object) = found["result"]["objectId"].as_str() else {
                return Ok(None);
            };
            let of = json!({"objectId": object});
            let node = self.ask(&session, "DOM.describeNode", of)?;
            let id = node["node"]["backendNodeId"].as_i64();
            let id = id.ok_or(Skip::Unreadable)?;
            if let Some(inner) = self.inner(tab, &session, id)? {
                session = inner;
                continue;
            }
            let written = json!({
                "objectId": object, "returnByValue": true,
                "functionDeclaration": "function() { return this.value ?? this.innerText ?? ''; }",
            });
            let written = self.ask(&session, "Runtime.callFunctionOn", written)?;
            let written = written["result"]["value"].as_str().unwrap_or_default();
            return Ok(Some((session, id, written.into())));
        }
    }

    /// Whether a password field has the keyboard in this page.
    pub fn has_password(&self, tab: &Tab) -> bool {
        let kind = format!(
            "((one) => ['iframe', 'frame', 'object'].includes(one?.localName) ? 'frame' : \
             one?.localName === 'input' && one.type === 'password' ? 'password' : '')({DEEPEST})"
        );
        let kind = json!({"expression": kind, "returnByValue": true});
        let kind = self.ask(&tab.session, "Runtime.evaluate", kind);
        match kind.as_ref().map(|kind| kind["result"]["value"].as_str()) {
            Ok(Some("password")) => true,
            Ok(Some("")) => false,
            // Of a frame in a process of its own the page knows nothing.
            _ => {
                let focus = self.focus_in(tab);
                focus.is_some_and(|one| one.role == Some(ElementRole::PasswordField))
            }
        }
    }

    fn focus_in(&self, tab: &Tab) -> Option<Control> {
        let (session, id, _) = self.focused(tab).ok()??;
        self.around(&session, id).ok()
    }
}

impl WindowReader for Reader {
    fn read(&self, what: &Read, goes_on: &dyn Fn() -> bool) -> Result<Table, Skip> {
        let tab = self.tab()?;
        let found = self.controls(&tab, what, goes_on)?;
        Ok(Table {
            pid: PID,
            window: tab.number,
            items: found.items,
            secure: found.secure,
            truncated: found.truncated,
        })
    }

    fn at(&self, point: Point) -> Result<Spot, Skip> {
        let tab = self.tab()?;
        let (session, id) = self.node_at(point)?;
        let control = self.around(&session, id)?;
        let described = json!({"backendNodeId": id});
        let described = self.ask(&session, "DOM.describeNode", described)?;
        let is_canvas = described["node"]["nodeName"] == "CANVAS";
        let laid = match control.role {
            None => None,
            // Its place, and how it stands, are the list's to say.
            Some(role) => {
                let [w, h] = self.0.size().map(f64::from);
                let page = Rect { w, h, ..EMPTY };
                let what = Read::quick(PID, tab.number, Vec::new(), page);
                let all = self.read(&what, &|| true)?;
                let listed = all.at(point).cloned();
                listed.filter(|one| one.role == role)
            }
        };
        Ok(Spot {
            pid: PID,
            app_id: Some(APP.into()),
            window: tab.number,
            surface: laid.is_none().then_some(match is_canvas {
                true => Surface::Canvas,
                false => Surface::Content,
            }),
            control: laid,
            beside: None,
        })
    }

    fn app_id(&self, _: i64) -> Option<String> {
        Some(APP.into())
    }
}

impl Under for Reader {
    fn control(&self, at: Point) -> Option<Control> {
        let (session, id) = self.node_at(at).ok()?;
        self.around(&session, id).ok()
    }

    fn focus(&self) -> Option<Control> {
        let tab = self.tab().ok()?;
        self.focus_in(&tab)
    }

    fn written(&self) -> Option<String> {
        let tab = self.tab().ok()?;
        self.focused(&tab).ok()?.map(|(.., text)| text)
    }

    fn title(&self, _: Option<Point>) -> Option<String> {
        self.tab().ok().map(|tab| tab.title())
    }

    fn windows(&self, _: Point) -> Vec<WindowAt> {
        vec![WindowAt {
            pid: PID,
            app_id: Some(APP.into()),
            may_let_through: false,
            covers_display: false,
            system: false,
        }]
    }

    fn window(&self, _: Point) -> Option<u32> {
        self.tab().ok().map(|tab| tab.number)
    }

    fn front(&self) -> Option<(i64, Option<u32>)> {
        Some((PID, self.tab().ok().map(|tab| tab.number)))
    }
}

impl ReadPage for Reader {
    /// As the page lays it out, a frame's after what is around it.
    fn lines(&self) -> Result<Vec<String>, String> {
        let gone = |skip: Skip| skip.in_words().to_string();
        let tab = self.tab().map_err(gone)?;
        let mut sessions = vec![tab.session.clone()];
        sessions.extend(tab.frames().into_values());
        let mut lines = Vec::new();
        for session in sessions {
            let text = json!({"expression": TEXT, "returnByValue": true});
            // A frame that is gone or busy has nothing to say.
            let Ok(text) = self.ask(&session, "Runtime.evaluate", text) else {
                continue;
            };
            let text = text["result"]["value"].as_str().unwrap_or_default();
            let text = text.lines().map(str::trim).filter(|line| !line.is_empty());
            lines.extend(text.map(String::from));
        }
        Ok(lines)
    }
}

/// The text of a document and of the frames of its own site in it.
const TEXT: &str = "(() => { const read = (document) => [document.body?.innerText ?? '', \
    ...[...document.querySelectorAll('iframe')].map((frame) => frame.contentDocument ? \
    read(frame.contentDocument) : '')].join('\\n'); return read(document); })()";

/// The page's mouse is nobody else's, so that everything is done with it; only what is out of
/// sight is brought into view by itself.
impl Controls for Reader {
    type One = (String, i64);

    fn find(&self, _: &Element, _: i64, _: Point) -> Result<Self::One, Miss> {
        Err(Miss::Other("a page is worked with its own mouse".into()))
    }

    fn value(&self, _: &Self::One) -> Option<Holds> {
        None
    }

    fn press(&self, _: &Self::One) -> Call {
        Call::Refused("a page is worked with its own mouse".into())
    }

    fn focus(&self, _: &Self::One) -> Call {
        Call::Refused("a page is worked with its own mouse".into())
    }

    fn has_keyboard(&self, _: &Self::One) -> bool {
        false
    }

    fn out_of_sight(
        &self,
        role: ElementRole,
        name: &str,
        place: Point,
        _: &Table,
        visible: &Rect,
    ) -> Result<Self::One, Miss> {
        let tab = self.tab().map_err(|_| Miss::NoAnswer)?;
        let mut what = Read::quick(PID, tab.number, Vec::new(), *visible).whole();
        what.out_of_sight = true;
        let found = self.controls(&tab, &what, &|| true);
        let found = found.map_err(|_| Miss::NoAnswer)?;
        let table = Table {
            pid: PID,
            window: tab.number,
            items: found.items,
            secure: Vec::new(),
            truncated: found.truncated,
        };
        let at = table.out_of_sight(role, name, place).map_err(Miss::Other)?;
        Ok(found.ids[at].clone())
    }

    fn in_sight(&self, (session, id): &Self::One, visible: &Rect) -> bool {
        let of = json!({"backendNodeId": id});
        let shape = self.ask(session, "DOM.getBoxModel", of).unwrap_or_default();
        let model = &shape["model"];
        let at = |nth: usize| model["border"][nth].as_f64();
        let (Some(x), Some(y)) = (at(0), at(1)) else {
            return false;
        };
        let size = |name: &str| model[name].as_f64().unwrap_or_default();
        let rect = Rect {
            x,
            y,
            w: size("width"),
            h: size("height"),
        };
        visible.holds(middle(&rect))
    }

    fn scroll_into_view(&self, (session, id): &Self::One) -> Call {
        let of = json!({"backendNodeId": id});
        match self
            .0
            .ask_of(session, "DOM.scrollIntoViewIfNeeded", of, ANSWER)
        {
            Ok(_) => Call::Done,
            Err(crate::cdp::Fault::Refused(why)) => Call::Refused(why),
            Err(_) => Call::NoAnswer,
        }
    }
}
