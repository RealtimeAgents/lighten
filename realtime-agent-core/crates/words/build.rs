//! Puts every file of `locales` into the library, each under its name: another language is another
//! file there and nothing else. The notes for translators stay out.

use std::fmt::Write;
use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=locales");
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    let files = std::fs::read_dir(&folder).expect("the crate has its locales");
    let mut files: Vec<_> = files.map(|file| file.expect("it lists").path()).collect();
    files.retain(|file| !file.ends_with("notes.json"));
    files.sort();
    let mut list = String::from("[\n");
    for file in files {
        let language = file.file_stem().expect("a file has a name");
        writeln!(list, "    ({language:?}, include_str!({file:?})),").expect("a string takes it");
    }
    list.push(']');
    let out = std::env::var_os("OUT_DIR").expect("cargo says where");
    std::fs::write(Path::new(&out).join("locales.rs"), list).expect("cargo's folder takes it");
}
