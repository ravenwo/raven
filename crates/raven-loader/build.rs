#[path = "winres.rs"]
mod winres;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=winres.rs");
    winres::embed(
        winres::Kind::Dll,
        "raven_loader.dll",
        "Raven runtime for Discord Phoenix",
        None,
    );
}
