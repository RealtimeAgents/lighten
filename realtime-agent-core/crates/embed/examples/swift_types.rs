//! Writes `realtime-agent-mac/Sources/ShellProtocol/Generated.swift`: what crosses between the Mac
//! shell and this library as Swift types, from the JSON Schema of the Rust ones. Run it after a
//! change of a type that crosses:
//!
//!   cargo run -p ra-embed --example swift_types
//!
//! It begins at [`ROOTS`] and follows what they hold, so a new type or a new field needs nothing
//! here. Where Swift says something in a way of its own, a table below says so. A schema of a form
//! that this does not know is an error, and so is an entry of a table that fits nothing any more.
//!
//! What the written code stands on is beside it, by hand: `Coding.swift`, `Messages.swift` and
//! `ShellProtocol.swift`.

use std::collections::BTreeSet;
use std::collections::btree_map::{BTreeMap, Entry};
use std::path::Path;

use ra_protocol::{MAX_ELEMENTS, MAX_LOCATED, MAX_WINDOW_ELEMENTS, MAX_WITHIN};
use serde_json::{Map, Value};

/// Where it begins: the two messages, what a session is begun with, and a hot key with its time, as
/// the shell's own parts hand it on.
const ROOTS: &[&str] = &["ShellEvent", "ShellCommand", "Hello", "Hotkey"];

/// The protocol's messages that have a type of their own in Swift: a variant that says the same holds
/// it. Every other variant has its fields itself.
const MESSAGES: &str =
    "Locate LocateFailed Located Ocr OcrFailed OcrResult Perceive Zoom ZoomFailed";

/// Types that are written by hand.
const BY_HAND: &str = "Wording";

/// What Swift has in a way of its own, by the name of a type, a value or a variant of it, or a field.
type Table = &'static [(&'static str, &'static str)];

/// Types and values that are called something else: `Capture` would hide the module of that name, and
/// the shell has an `Element` of its own, what a risky action lands on.
const NAMES: Table = &[
    ("AnswerName", "Answer"),
    ("Capture", "CaptureConfig"),
    ("Element", "ScreenElement"),
    ("PauseAnswer.continue", "goOn"),
];

/// The one field of a variant, where it has no label.
const BARE: Table = &[
    ("ShellCommand.progress.progress", "_"),
    ("ShellCommand.show.show", "_"),
    ("ShellCommand.standing.standing", "_"),
    ("ShellEvent.live_muted.muted", "_"),
];

/// Fields whose type is not what the schema alone gives: any two numbers are a pair, base64 is a
/// string, what goes on to a page may be anything, and words that the library says in the user's
/// language already are a plain text.
const TYPES: Table = &[
    ("Display.size", "Size"),
    ("ShellCommand.ended.error", "String"),
    ("ShellCommand.live_action.detail", "String"),
    ("ShellCommand.live_audio.pcm", "Data"),
    ("ShellCommand.live_state.reason", "String"),
    ("ShellCommand.progress.progress", "ProgressStep"),
    ("ShellCommand.standing.standing", "Standing"),
    ("ShowText.text", "String"),
    ("Way.passwords", "[[UInt32]]"),
];

/// Fields that are one value of this type together with those named after it: `Messages.swift` says
/// how it is read and written.
const PARTS: Table = &[
    ("ShellCommand.judge.confirm", "Confirm words"),
    ("ShellCommand.show_confirm.confirm", "Confirm words"),
    ("ShellCommand.show_question.confirm", "Confirm words"),
    ("ShellEvent.posted.outcome", "Outcome detail progress"),
];

/// What comes first where the order is another than this: what is always there, as declared, and then
/// the rest by name. (The schema does not say how the rest is declared.) Whoever makes a value or
/// takes one apart writes that order.
const ORDER: Table = &[
    ("Action.click", "at"),
    ("Action.drag", "from"),
    ("Action.mouse_down", "at"),
    ("Action.mouse_up", "at"),
    ("Action.scroll", "at"),
    ("Element", "role name within value"),
    ("Frontmost", "app bundle_id"),
    ("HasKeyboard", "role"),
    ("Located", "request_id elements surface beside"),
    ("ShellCommand.judge", "action_id action geometry pid window"),
    ("ShellCommand.live_action", "line status reason"),
    (
        "ShellCommand.post",
        "action_id action geometry background pointer borrow pid window",
    ),
    (
        "ShellEvent.frame",
        "frame_id captured_us geometry changed skipped frontmost pointer",
    ),
    ("ShellEvent.live_start", "text_only goes_on"),
    ("ShellEvent.status", "code detail"),
    ("Show", "state text"),
    ("Way", "by why opened passwords"),
];

const TABLES: [Table; 5] = [NAMES, BARE, TYPES, PARTS, ORDER];

/// The limits that both sides keep to.
const LIMITS: [(&str, usize, &str); 4] = [
    ("maxElements", MAX_ELEMENTS, "elements of a frame"),
    (
        "maxWindowElements",
        MAX_WINDOW_ELEMENTS,
        "elements of a window, read on beside the frames",
    ),
    (
        "maxWithin",
        MAX_WITHIN,
        "characters of an element's `within`",
    ),
    ("maxLocated", MAX_LOCATED, "controls of a `Located`"),
];

/// Swift's own words: names only between backticks.
const RESERVED: &str = "as break case catch class continue default defer do else enum extension \
    false for func guard if import in init inout internal is let nil operator private protocol \
    public repeat return self static struct subscript super switch throw throws true try typealias \
    var where while";

/// The longest line of the Swift code.
const WIDTH: usize = 120;

fn main() {
    let file = "../../../realtime-agent-mac/Sources/ShellProtocol/Generated.swift";
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    let text = swift(&ra_protocol::schema(), &ra_embed::messages::schema());
    std::fs::write(&file, text).unwrap_or_else(|why| panic!("{}: {why}", file.display()));
}

/// The file, from the schemas of [`ra_protocol::schema`] and [`ra_embed::messages::schema`].
pub fn swift(protocol: &Value, library: &Value) -> String {
    let mut types = Types::default();
    for direction in ["shell_to_core", "core_to_shell"] {
        types.learn(&protocol[direction]["$defs"]);
        for message in list(&protocol[direction]["oneOf"]) {
            let name = pascal(tag(message).1);
            if has(MESSAGES, &name) || ROOTS.contains(&name.as_str()) {
                types.schemas.insert(name, message.clone());
            }
        }
    }
    for (name, messages) in [
        ("ShellEvent", "shell_events"),
        ("ShellCommand", "shell_commands"),
    ] {
        types.learn(&library[messages]["$defs"]);
        types.schemas.insert(name.into(), library[messages].clone());
    }

    let mut text = format!(
        "// Made from the Rust types by `cargo run -p ra-embed --example swift_types`\n\
         // (realtime-agent-core/crates/embed/examples/swift_types.rs). Do not change it by hand.\n\n\
         import Foundation\n\n\
         /// What `Hello.protocol` holds. A shell and a core of different versions do not start.\n\
         public let protocolName = \"{}\"\n",
        ra_protocol::PROTOCOL
    );
    for (name, most, of) in LIMITS {
        text += &format!("\n/// The most {of}.\npublic let {name} = {most}\n");
    }
    for made in types.follow(ROOTS) {
        text += &format!("\n{made}");
    }
    text
}

#[derive(Default)]
struct Types {
    schemas: BTreeMap<String, Value>,
    /// Those that something refers to.
    wanted: BTreeSet<String>,
    /// The entries of the tables that fitted something.
    used: BTreeSet<&'static str>,
}

impl Types {
    /// Takes in the types beside a schema.
    fn learn(&mut self, types: &Value) {
        for (name, of) in object(types) {
            let before = self.schemas.insert(name.clone(), of.clone());
            let same = before.is_none_or(|before| before == *of);
            assert!(same, "two types are called {name}");
        }
    }

    /// The types of these names, and after them all that they hold.
    fn follow(&mut self, roots: &[&str]) -> Vec<String> {
        let mut made: Vec<_> = roots.iter().map(|root| self.declare(root)).collect();
        let mut held = BTreeMap::new();
        while let Some(name) = self.wanted.pop_first() {
            if let Entry::Vacant(place) = held.entry(name) {
                let made = self.declare(place.key());
                place.insert(made);
            }
        }
        made.extend(held.into_values());
        for (key, _) in TABLES.into_iter().flatten() {
            assert!(self.used.contains(key), "nothing is called {key} any more");
        }
        made
    }

    /// What a table says of `key`.
    fn said(&mut self, table: Table, key: &str) -> Option<&'static str> {
        let (key, says) = table.iter().find(|(of, _)| *of == key)?;
        self.used.insert(key);
        Some(says)
    }

    fn declare(&mut self, name: &str) -> String {
        let schema = self.schemas.get(name).cloned();
        let schema = schema.unwrap_or_else(|| panic!("no type is called {name}"));
        let swift = self.said(NAMES, name).unwrap_or(name);
        let declared = if let Some(values) = strings(&schema) {
            self.names(name, swift, &values)
        } else if schema.get("oneOf").is_some() {
            self.tagged(name, swift, &schema)
        } else {
            self.object(name, swift, &schema)
        };
        docs("", None, &schema) + &declared
    }

    /// An enum of names.
    fn names(&mut self, path: &str, swift: &str, values: &[Value]) -> String {
        let mut text = format!("public enum {swift}: String, CaseIterable, Codable, Sendable {{\n");
        for value in values {
            let name = text_of(&value["const"]);
            let case = self.said(NAMES, &format!("{path}.{name}"));
            let case = case.map_or_else(|| camel(name), String::from);
            text += &docs("    ", None, value);
            text += &format!("    case {}", quoted(&case));
            if case != name {
                text += &format!(" = \"{name}\"");
            }
            text += "\n";
        }
        text + "}\n"
    }

    fn object(&mut self, path: &str, swift: &str, schema: &Value) -> String {
        let fields = self.fields(path, schema);
        let mut text = format!("public struct {swift}: Codable, ByField, Equatable, Sendable {{\n");
        for field in &fields {
            text += &docs("    ", None, &field.schema);
            text += &format!("    public var {}: {}\n", quoted(&field.name), field.of());
        }
        let taken = fields.iter().map(Field::parameter);
        text += &format!("\n{}", listed("    ", "public init", taken, " {"));
        for Field { name, .. } in &fields {
            text += &format!("        self.{name} = {}\n", quoted(name));
        }
        text += "    }\n\n    init(_ fields: inout Fields) throws {\n";
        for field in &fields {
            text += &format!("        {} = {}\n", quoted(&field.name), field.read());
        }
        text += "    }\n\n    func write(_ object: inout Object) throws {\n";
        for field in &fields {
            text += &format!("        {}\n", field.write());
        }
        text + "    }\n\n" + CODABLE + "}\n"
    }

    /// An enum that a field tells apart, its variants objects.
    fn tagged(&mut self, path: &str, swift: &str, schema: &Value) -> String {
        only(schema, &["oneOf", "$defs", "$schema", "title"]);
        let variants = list(&schema["oneOf"]);
        let by = tag(&variants[0]).0;
        let (mut cases, mut reads, mut writes) = (String::new(), String::new(), String::new());
        for variant in variants {
            let (key, value) = tag(variant);
            assert!(key == by, "{path} is told apart by {by} and by {key}");
            let (case, message) = (camel(value), pascal(value));
            let [mut taken, mut read, mut bound, mut written] = [const { Vec::new() }; 4];
            let mut says = docs("    ", None, variant);
            if has(MESSAGES, &message) {
                let same = untagged(variant) == untagged(&self.schemas[&message]);
                assert!(same, "{path}.{value} is not a {message} any more");
                read.push(format!("try {message}(&fields)"));
                bound.push(format!("let {case}"));
                written.push(format!("try {case}.write(&object)"));
                self.wanted.insert(message.clone());
                taken.push(message);
            } else {
                for field in self.fields(&format!("{path}.{value}"), variant) {
                    says += &docs("    ", Some(&field.name), &field.schema);
                    taken.push(field.parameter());
                    read.push(field.label() + &field.read());
                    bound.push(format!("let {}", quoted(&field.name)));
                    written.push(field.write());
                }
            }
            cases += &says;
            cases += &listed("    ", &format!("case {}", quoted(&case)), taken, "");
            reads += &format!("        case \"{value}\":\n");
            reads += &listed("            ", &format!("self = .{case}"), read, "");
            writes += &listed("        ", &format!("case .{case}"), bound, ":");
            writes += &format!("            try object.encode(\"{value}\", forKey: \"{by}\")\n");
            for write in written {
                writes += &format!("            {write}\n");
            }
        }
        format!(
            "public enum {swift}: Codable, ByField, Equatable, Sendable {{\n{cases}\n\
            \x20   init(_ fields: inout Fields) throws {{\n\
            \x20       let tag: String = try fields.get(\"{by}\")\n\
            \x20       switch tag {{\n{reads}\
            \x20       default: throw fields.unknown(\"{by}\", tag)\n\
            \x20       }}\n    }}\n\n\
            \x20   func write(_ object: inout Object) throws {{\n\
            \x20       switch self {{\n{writes}        }}\n    }}\n\n{CODABLE}}}\n"
        )
    }

    /// The fields of an object but for its tag, in Swift's order.
    fn fields(&mut self, path: &str, schema: &Value) -> Vec<Field> {
        only(schema, &["type", "properties", "required"]);
        let properties = object(&schema["properties"]);
        let required = schema["required"].as_array().into_iter().flatten();
        let always: Vec<_> = required.map(text_of).collect();
        let first = self
            .said(ORDER, path)
            .unwrap_or_default()
            .split_whitespace();
        let keys = first.chain(always.iter().copied());
        let mut done = BTreeSet::new();
        let mut fields = Vec::new();
        for key in keys.chain(properties.keys().map(String::as_str)) {
            let schema = properties.get(key);
            let schema = schema.unwrap_or_else(|| panic!("{path} has no field {key}"));
            if !done.insert(key) || schema.get("const").is_some() {
                continue;
            }
            let (path, (schema, or_null)) = (format!("{path}.{key}"), or_null(schema));
            let mut of = match self.said(TYPES, &path) {
                Some(of) => of.to_string(),
                None => self.of(&schema),
            };
            let mut there = match of.as_str() {
                _ if or_null => There::OrNil,
                _ if always.contains(&key) => There::Always,
                "Bool" => There::OrFalse,
                list if list.starts_with('[') => There::OrEmpty,
                _ => panic!("{path} may be left out, and nothing says what it is then"),
            };
            if let Some(parts) = self.said(PARTS, &path) {
                let mut parts = parts.split_whitespace();
                (of, there) = (parts.next().expect("a type").into(), There::InParts);
                for part in parts {
                    done.insert(part);
                    self.of(&self::or_null(&properties[part]).0);
                }
            }
            fields.push(Field {
                key: key.into(),
                name: camel(key),
                bare: self.said(BARE, &path).is_some(),
                of,
                there,
                schema,
            });
        }
        fields
    }

    /// The Swift type of a value.
    fn of(&mut self, schema: &Value) -> String {
        if let Some(name) = schema.get("$ref") {
            only(schema, &["$ref"]);
            let name = text_of(name).trim_start_matches("#/$defs/");
            if !has(BY_HAND, name) {
                self.wanted.insert(name.to_string());
            }
            return self.said(NAMES, name).unwrap_or(name).to_string();
        }
        let format = schema.get("format").map(text_of);
        match (text_of(&schema["type"]), format) {
            ("array", None) => {
                only(schema, &["type", "items", "minItems", "maxItems"]);
                let item = self.of(&schema["items"]);
                let length = |key| schema.get(key).and_then(Value::as_u64);
                match (length("minItems"), length("maxItems"), item.as_str()) {
                    (None, None, _) => format!("[{item}]"),
                    (Some(2), Some(2), "Double") => "Point".into(),
                    (Some(2), Some(2), "UInt32") => "PixelSize".into(),
                    _ => unknown(schema),
                }
            }
            (of, format) => {
                only(schema, &["type", "format", "minimum", "maximum"]);
                let of = match (of, format) {
                    ("boolean", None) => "Bool",
                    ("string", None) => "String",
                    ("number", Some("double")) => "Double",
                    ("integer", Some("uint")) => "Int",
                    ("integer", Some("uint8")) => "UInt8",
                    ("integer", Some("uint32")) => "UInt32",
                    ("integer", Some("uint64")) => "UInt64",
                    ("integer", Some("int64")) => "Int64",
                    _ => unknown(schema),
                };
                of.into()
            }
        }
    }
}

/// One field of an object.
struct Field {
    /// As the JSON has it.
    key: String,
    name: String,
    /// It has no label where its variant is made.
    bare: bool,
    of: String,
    there: There,
    schema: Value,
}

/// Whether a field is always there, and what Swift has where it is not. What is as if it were not
/// there is not written.
#[derive(Clone, Copy)]
enum There {
    Always,
    OrNil,
    OrFalse,
    OrEmpty,
    /// See [`PARTS`].
    InParts,
}

impl Field {
    fn of(&self) -> String {
        match self.there {
            There::OrNil => format!("{}?", self.of),
            _ => self.of.clone(),
        }
    }

    fn label(&self) -> String {
        match self.bare {
            true => String::new(),
            false => format!("{}: ", self.name),
        }
    }

    fn parameter(&self) -> String {
        let without = match self.there {
            There::Always | There::InParts => "",
            There::OrNil => " = nil",
            There::OrFalse => " = false",
            There::OrEmpty => " = []",
        };
        self.label() + &self.of() + without
    }

    fn read(&self) -> String {
        let key = &self.key;
        match self.there {
            There::Always => format!("try fields.get(\"{key}\")"),
            There::OrNil => format!("try fields.maybe(\"{key}\")"),
            There::OrFalse => format!("try fields.maybe(\"{key}\") ?? false"),
            There::OrEmpty => format!("try fields.maybe(\"{key}\") ?? []"),
            There::InParts => format!("try {}(parts: &fields)", self.of),
        }
    }

    fn write(&self) -> String {
        let (key, name) = (&self.key, quoted(&self.name));
        let encode = format!("try object.encode({name}, forKey: \"{key}\")");
        match self.there {
            There::Always => encode,
            There::OrNil => format!("try object.encodeIfPresent({name}, forKey: \"{key}\")"),
            There::OrFalse => format!("if {name} {{ {encode} }}"),
            There::OrEmpty => format!("if !{name}.isEmpty {{ {encode} }}"),
            There::InParts => format!("try {name}.write(parts: &object)"),
        }
    }
}

/// What makes a type that reads and writes itself field by field Swift's `Codable`.
const CODABLE: &str = "\
\x20   public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
";

// ---- the schema ----

fn unknown(schema: &Value) -> ! {
    panic!("a schema of a form that swift_types.rs does not know: {schema:#}")
}

/// Refuses a schema that says more than what is read here.
fn only(schema: &Value, known: &[&str]) {
    // What a list or a flag is when it is left out is in `There`; all objects are closed in Swift.
    let besides = ["description", "default", "additionalProperties"];
    if (object(schema).keys())
        .any(|key| !known.contains(&key.as_str()) && !besides.contains(&key.as_str()))
    {
        unknown(schema)
    }
}

fn object(schema: &Value) -> &Map<String, Value> {
    schema.as_object().unwrap_or_else(|| unknown(schema))
}

fn list(schema: &Value) -> &[Value] {
    schema.as_array().unwrap_or_else(|| unknown(schema))
}

fn text_of(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| unknown(value))
}

/// The field that tells a variant from the others, and its value.
fn tag(variant: &Value) -> (&str, &str) {
    let tags = object(&variant["properties"]).iter();
    let mut tags = tags.filter_map(|(key, of)| Some((key.as_str(), of.get("const")?.as_str()?)));
    match (tags.next(), tags.next()) {
        (Some(tag), None) => tag,
        _ => unknown(variant),
    }
}

/// An object's fields without its tag, to compare.
fn untagged(schema: &Value) -> (Map<String, Value>, BTreeSet<&str>) {
    let key = tag(schema).0;
    let mut properties = object(&schema["properties"]).clone();
    properties.remove(key);
    let required = list(&schema["required"]).iter().map(text_of);
    (properties, required.filter(|of| *of != key).collect())
}

/// The names of an enum of names, each as a schema of its own; those that nothing is said of are in
/// one.
fn strings(schema: &Value) -> Option<Vec<Value>> {
    if let Some(names) = schema.get("enum") {
        only(schema, &["type", "enum"]);
        let names = list(names).iter();
        return Some(
            names
                .map(|name| serde_json::json!({"const": name}))
                .collect(),
        );
    }
    if schema.get("const").is_some() {
        only(schema, &["type", "const"]);
        return Some(vec![schema.clone()]);
    }
    let parts = schema.get("oneOf")?.as_array()?;
    let parts: Option<Vec<_>> = parts.iter().map(strings).collect();
    parts.map(|parts| parts.concat())
}

/// What a schema is but for null, and whether it may be null.
fn or_null(schema: &Value) -> (Value, bool) {
    let mut one = schema.clone();
    let null = |of: &Value| of == "null" || of["type"] == "null";
    for key in ["anyOf", "type"] {
        let Some([of, or]) = schema[key].as_array().map(Vec::as_slice) else {
            continue;
        };
        if !null(or) {
            unknown(schema)
        }
        if key == "type" {
            one["type"] = of.clone();
        } else {
            only(schema, &["anyOf"]);
            one = of.clone();
            if let Some(says) = schema.get("description") {
                one["description"] = says.clone();
            }
        }
        return (one, true);
    }
    (one, false)
}

// ---- Swift ----

/// `frame_id` and `ocr.result` as Swift has them: `frameId`, `ocrResult`.
fn camel(name: &str) -> String {
    let pascal = pascal(name);
    pascal[..1].to_lowercase() + &pascal[1..]
}

/// Whether a list of words has this one.
fn has(words: &str, word: &str) -> bool {
    words.split_whitespace().any(|of| of == word)
}

fn pascal(name: &str) -> String {
    let words = name.split(['_', '.']);
    words
        .map(|word| word[..1].to_uppercase() + &word[1..])
        .collect()
}

fn quoted(name: &str) -> String {
    match has(RESERVED, name) {
        true => format!("`{name}`"),
        false => name.into(),
    }
}

/// `open` with a list in brackets, if there is anything in it: on one line where there is room, else
/// on lines of its own.
fn listed(
    indent: &str,
    open: &str,
    items: impl IntoIterator<Item = String>,
    close: &str,
) -> String {
    let items: Vec<_> = items.into_iter().collect();
    if items.is_empty() {
        return format!("{indent}{open}{close}\n");
    }
    let whole = format!("{indent}{open}({}){close}\n", items.join(", "));
    if whole.len() <= WIDTH + 1 {
        return whole;
    }
    let mut text = String::new();
    let mut line = format!("{indent}{open}(");
    for item in items {
        // One more for what is after it.
        if line.ends_with('(') || line.len() + item.len() + 2 > WIDTH {
            text += &format!("{line}\n");
            line = format!("{indent}    {item},");
        } else {
            line += &format!(" {item},");
        }
    }
    text += line.trim_end_matches(',');
    // What opens a body stands on a line of its own.
    if close == " {" {
        text += &format!("\n{indent}");
    }
    text + ")" + close + "\n"
}

/// What Rust says of it. A variant's field has no place of its own for that: it is an item, by its
/// `name`, under what is said of the variant.
fn docs(indent: &str, name: Option<&str>, schema: &Value) -> String {
    let says = linked(schema.get("description").map_or("", text_of));
    let mut text = String::new();
    for (at, line) in says.lines().enumerate() {
        let line = match name {
            Some(name) if at == 0 => format!("- {name}: {line}"),
            Some(_) => format!("  {line}"),
            None => line.into(),
        };
        text += &format!("{}\n", format!("{indent}/// {line}").trim_end());
    }
    text
}

/// Rust's links as Swift's names: ``[`Frontmost::bundle_id`]`` is `Frontmost.bundleId`.
fn linked(says: &str) -> String {
    let mut text = String::new();
    let mut rest = says;
    while let Some((before, after)) = rest.split_once("[`") {
        let (link, after) = after.split_once("`]").expect("a link has an end");
        let path = link.split("::").filter(|of| !of.starts_with("ra_"));
        let names = path.enumerate().map(|(at, name)| {
            let is_type = at == 0 && name.starts_with(char::is_uppercase);
            let is_limit = name.len() > 1 && !name.contains(char::is_lowercase);
            match NAMES.iter().find(|(of, _)| *of == name) {
                Some((_, swift)) if is_type => swift.to_string(),
                _ if is_limit => camel(&name.to_lowercase()),
                _ if is_type => name.into(),
                _ => camel(name),
            }
        });
        text += &format!("{before}`{}`", names.collect::<Vec<_>>().join("."));
        // Where the link goes, when it says so beside.
        rest = match after.strip_prefix('(').and_then(|of| of.split_once(')')) {
            Some((_, after)) => after,
            None => after,
        };
    }
    text + rest
}
