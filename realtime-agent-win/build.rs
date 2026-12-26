//! Puts the icon, the manifest and the version into the programs, where Windows looks for them: its
//! Task Manager, its list of what opens at the login and the taskbar's settings call a program by the
//! name that stands there.

fn main() {
    println!("cargo:rerun-if-changed=resources");
    println!("cargo:rerun-if-env-changed=RA_VERSION");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // As `VERSION` has it (src/lib.rs); Windows wants four numbers too.
        let version = std::env::var("RA_VERSION");
        let version = version.unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
        let numbers = version.split('.').map(|one| one.parse().unwrap_or(0_u16));
        let numbers: Vec<String> = numbers
            .chain([0; 4])
            .take(4)
            .map(|one| one.to_string())
            .collect();
        let macros = [
            format!("VERSION_TEXT=\"{version}\""),
            format!("VERSION_NUMBERS={}", numbers.join(",")),
        ];
        embed_resource::compile("resources/app.rc", embed_resource::ParamsMacros(macros))
            .manifest_required()
            .expect("the resource compiler takes resources/app.rc");
    }
}
