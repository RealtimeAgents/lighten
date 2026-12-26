//! Prints the protocol's JSON Schema; `protocol/shell-1.schema.json` is this output.

fn main() {
    println!(
        "{}",
        serde_json::to_string_pretty(&ra_protocol::schema()).expect("a schema is plain JSON")
    );
}
