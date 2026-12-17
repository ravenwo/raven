#[path = "winres.rs"]
mod winres;

fn main() {
    winres::embed(
        winres::Kind::Dll,
        "raven_loader.dll",
        "Raven runtime for Discord Phoenix",
        None,
    );
}
